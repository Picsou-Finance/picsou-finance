//! KrakenAdapter: private reads signed with Kraken's API-Sign (HMAC-SHA512 over the URI path and
//! the SHA-256 of nonce + body, keyed by the base64-decoded secret). The key needs the "Query
//! Funds" permission only. Balance lists spot, staking and Auto Earn; a staked balance carries a
//! suffix (DOT.S, XBT.M, ETH2.S...) and is reported as STAKING of its base asset. Any other suffix
//! (.T, tokenized assets) is not a crypto position: it is skipped, not synced. Balance leaves out
//! the vaults: Earn/Allocations has them, next to amounts Balance already counts, so only what
//! `vaults_of` tells apart is added, as LENDING.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use rust_decimal::Decimal;
use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};

use super::model::{ExchangeCredentials, ExchangePosition, ExchangeType, Product};
use super::port::{
    ExchangePort, FetchError, checked_quantity_sum, describe, is_blank, is_json, json_decimal,
    scalar_text, truncate,
};
use crate::AppState;
use crate::clock::AppClock;
use crate::native_sidecars::common::{ReadBodyError, read_capped_bytes};

const TIMEOUT: Duration = Duration::from_secs(10);
const BALANCE_PATH: &str = "/0/private/Balance";
const ALLOCATIONS_PATH: &str = "/0/private/Earn/Allocations";
const STRATEGIES_PATH: &str = "/0/private/Earn/Strategies";
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_EARN_PAGES: usize = 10;

/// The last nonce sent, held across the request. Kraken refuses a nonce that is not above the
/// key's previous one: adding an exchange calls Balance twice (connection test, then sync) within
/// one millisecond, and two syncs can overlap, so calls are numbered and sent one at a time.
static LAST_NONCE: tokio::sync::Mutex<u64> = tokio::sync::Mutex::const_new(0);

/// Epoch milliseconds, or one above the last nonce when the clock has not moved past it.
fn next_nonce(last: u64, now_millis: i64) -> u64 {
    u64::try_from(now_millis).unwrap_or(0).max(last + 1)
}

const REJECTED: &str =
    "Kraken rejected the API key. Check that it is active and has the \"Query Funds\" permission.";
const NOT_BASE64: &str =
    "This Kraken API secret is not valid. Copy the private key again from Kraken.";
const PERMISSION_DENIED: &str = "EGeneral:Permission denied";
/// Kraken's fee credits: a balance, but not an asset.
const FEE_CREDITS: &str = "KFEE";

/// Kraken's legacy asset codes, and its own names for BTC, DOGE and XNO (Nano, listed under its
/// pre-rebrand code).
const LEGACY_NAMES: &[(&str, &str)] = &[
    ("XXBT", "BTC"),
    ("XBT", "BTC"),
    ("XXDG", "DOGE"),
    ("XDG", "DOGE"),
    ("XETH", "ETH"),
    ("XETC", "ETC"),
    ("XLTC", "LTC"),
    ("XMLN", "MLN"),
    ("XREP", "REP"),
    ("XXLM", "XLM"),
    ("XXMR", "XMR"),
    ("XXRP", "XRP"),
    ("XZEC", "ZEC"),
    ("NANO", "XNO"),
    ("ZAUD", "AUD"),
    ("ZCAD", "CAD"),
    ("ZCHF", "CHF"),
    ("ZEUR", "EUR"),
    ("ZGBP", "GBP"),
    ("ZJPY", "JPY"),
    ("ZKRW", "KRW"),
    ("ZUSD", "USD"),
];

/// Tickers this adapter synced before LEGACY_NAMES mapped them.
const RENAMED_TICKERS: &[(&str, &str)] = &[("NANO", "XNO")];

/// A failed call: the error code Kraken answered, or anything else that went wrong.
enum CallError {
    Kraken(String),
    Fetch(FetchError),
}

impl From<FetchError> for CallError {
    fn from(error: FetchError) -> Self {
        Self::Fetch(error)
    }
}

impl From<CallError> for FetchError {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Kraken(code) => error_of(&code),
            CallError::Fetch(error) => error,
        }
    }
}

fn unreadable(path: &str) -> FetchError {
    FetchError::Sync(format!(
        "Kraken returned an unreadable response for {path}."
    ))
}

pub struct Kraken<'a> {
    http: &'a reqwest::Client,
    base_url: &'a str,
    clock: &'a AppClock,
}

impl<'a> Kraken<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self {
            http: &state.http,
            base_url: state.config.sync_url("kraken"),
            clock: &state.clock,
        }
    }

    /// A signed read: the `result` object, or the failure Kraken reported.
    async fn call(
        &self,
        credentials: &ExchangeCredentials,
        path: &str,
        cursor: Option<&str>,
    ) -> Result<serde_json::Map<String, Value>, CallError> {
        let secret = credentials
            .api_secret
            .as_deref()
            .ok_or_else(|| FetchError::Unexpected("Kraken signing failed: no API secret".into()))?;
        let mut last_nonce = LAST_NONCE.lock().await;
        *last_nonce = next_nonce(*last_nonce, self.clock.now().timestamp_millis());
        let nonce = last_nonce.to_string();
        let mut body = format!("nonce={nonce}");
        if let Some(cursor) = cursor {
            body.push_str("&cursor=");
            body.extend(url::form_urlencoded::byte_serialize(cursor.as_bytes()));
        }
        let signature =
            sign(secret, path, &nonce, &body).ok_or_else(|| FetchError::Sync(NOT_BASE64.into()))?;
        let url = format!("{}{path}", self.base_url.trim_end_matches('/'));
        let response = self
            .http
            .post(url)
            .header("API-Key", &credentials.api_key)
            .header("API-Sign", signature)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| FetchError::Unexpected(describe(&e)))?;
        let status = response.status();
        let json = is_json(&response);
        let bytes = read_capped_bytes(response, MAX_RESPONSE_BYTES)
            .await
            .map_err(|e| match e {
                ReadBodyError::Transport(err) => FetchError::Unexpected(describe(&err)),
                ReadBodyError::TooLarge { .. } => {
                    FetchError::Unexpected(format!("unreadable body from POST {path}"))
                }
            })?;
        drop(last_nonce);
        if !status.is_success() {
            return Err(FetchError::Unexpected(format!(
                "{status} from POST {path}: {}",
                truncate(&bytes)
            ))
            .into());
        }
        if is_blank(&bytes) {
            return Err(
                FetchError::Sync(format!("Kraken returned an empty response for {path}.")).into(),
            );
        }
        if !json {
            return Err(unreadable(path).into());
        }
        let Ok(Value::Object(mut envelope)) = serde_json::from_slice::<Value>(&bytes) else {
            return Err(unreadable(path).into());
        };
        let errors: Vec<String> = match envelope.get("error") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .ok_or_else(|| unreadable(path))?,
            Some(_) => return Err(unreadable(path).into()),
        };
        // Kraken prefixes each entry with its severity: "E" fails the call, "W" rides along with a
        // valid result.
        let (warnings, failures): (Vec<_>, Vec<_>) =
            errors.iter().partition(|e| e.starts_with('W'));
        if let Some(first) = failures.first() {
            return Err(CallError::Kraken((*first).clone()));
        }
        for warning in warnings {
            tracing::warn!("Kraken: {warning} on {path}");
        }
        match envelope.remove("result") {
            Some(Value::Object(result)) => Ok(result),
            _ => Err(unreadable(path).into()),
        }
    }

    /// Every item of an Earn list, by strategy id. Kraken documents no paging for allocations, but
    /// its example answer carries a cursor: it is followed until a page brings nothing new.
    async fn earn_items(
        &self,
        credentials: &ExchangeCredentials,
        path: &str,
        id_field: &str,
    ) -> Result<BTreeMap<String, Value>, CallError> {
        let mut items = BTreeMap::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_EARN_PAGES {
            let mut page = self.call(credentials, path, cursor.as_deref()).await?;
            let Some(Value::Array(rows)) = page.remove("items") else {
                return Err(unreadable(path).into());
            };
            let known = items.len();
            for row in rows {
                let id = row[id_field].as_str().ok_or_else(|| unreadable(path))?;
                items.insert(id.to_owned(), row);
            }
            cursor = scalar_text(page.get("next_cursor").unwrap_or(&Value::Null))
                .map_err(|()| unreadable(path))?
                .filter(|next| !next.is_empty());
            if cursor.is_none() || items.len() == known {
                return Ok(items);
            }
        }
        Err(FetchError::Unexpected(format!("too many pages from POST {path}")).into())
    }

    /// The vault amounts per asset, given the staked balance of each asset.
    async fn vaults(
        &self,
        credentials: &ExchangeCredentials,
        staked: &BTreeMap<String, Decimal>,
    ) -> Result<BTreeMap<String, Decimal>, FetchError> {
        let items = self
            .earn_items(credentials, ALLOCATIONS_PATH, "strategy_id")
            .await;
        let items = match items {
            // Balance was just read with this key: an account without Earn has no vault either.
            Err(CallError::Kraken(code)) if code == PERMISSION_DENIED => {
                tracing::warn!("Kraken: Earn refused the key, synced without the vaults");
                return Ok(BTreeMap::new());
            }
            items => items?,
        };
        let allocations = allocations_of(&items)?;
        if allocations.iter().all(|allocation| allocation.has_payout) {
            return Ok(BTreeMap::new());
        }
        let strategies = self.earn_items(credentials, STRATEGIES_PATH, "id").await?;
        vaults_of(&allocations, &strategies, staked)
    }
}

/// An amount held in one Earn strategy.
struct Allocation {
    strategy: String,
    symbol: String,
    amount: Decimal,
    has_payout: bool,
}

/// The allocations that hold something: Kraken also lists the strategies used in the past.
fn allocations_of(items: &BTreeMap<String, Value>) -> Result<Vec<Allocation>, FetchError> {
    let mut allocations = Vec::new();
    for (strategy, item) in items {
        let amount = json_decimal(item.pointer("/amount_allocated/total/native"))
            .ok()
            .flatten()
            .ok_or_else(|| unreadable(ALLOCATIONS_PATH))?;
        let asset = item["native_asset"]
            .as_str()
            .ok_or_else(|| unreadable(ALLOCATIONS_PATH))?;
        if amount <= Decimal::ZERO {
            continue;
        }
        let Some((_, symbol)) = position_of(asset) else {
            tracing::warn!("Kraken: skipped an allocation of {asset}, not a crypto asset");
            continue;
        };
        allocations.push(Allocation {
            strategy: strategy.clone(),
            symbol,
            amount,
            has_payout: !item["payout"].is_null(),
        });
    }
    Ok(allocations)
}

/// Kraken has no field that says "vault". A vault is an allocation that Earn/Strategies does not
/// list and that has no payout period. Neither is documented as proof, so the staked balance has
/// the last word: what the other allocations leave unexplained there is staking, not a vault.
/// Auto Earn (flex) counts on neither side: it earns on the spot balance.
fn vaults_of(
    allocations: &[Allocation],
    strategies: &BTreeMap<String, Value>,
    staked: &BTreeMap<String, Decimal>,
) -> Result<BTreeMap<String, Decimal>, FetchError> {
    let mut candidates: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut explained: BTreeMap<String, Decimal> = BTreeMap::new();
    for allocation in allocations {
        let totals = match strategies.get(&allocation.strategy) {
            Some(listed) if listed["lock_type"]["type"] == "flex" => continue,
            None if !allocation.has_payout => &mut candidates,
            _ => &mut explained,
        };
        let total = totals.entry(allocation.symbol.clone()).or_default();
        *total = checked_quantity_sum(ExchangeType::Kraken, *total, allocation.amount)?;
    }
    let of = |totals: &BTreeMap<String, Decimal>, symbol: &str| {
        totals.get(symbol).copied().unwrap_or_default()
    };
    for (symbol, amount) in &mut candidates {
        let unexplained = of(staked, symbol) - of(&explained, symbol);
        *amount -= unexplained.max(Decimal::ZERO);
    }
    candidates.retain(|_, amount| *amount > Decimal::ZERO);
    Ok(candidates)
}

/// Kraken's API-Sign: None when the secret is not base64, which Kraken always issues.
pub fn sign(secret: &str, path: &str, nonce: &str, body: &str) -> Option<String> {
    let key = STANDARD.decode(secret.trim()).ok()?;
    let digest = Sha256::digest(format!("{nonce}{body}").as_bytes());
    let mut mac = Hmac::<Sha512>::new_from_slice(&key).expect("HMAC takes any key length");
    mac.update(path.as_bytes());
    mac.update(&digest);
    Some(STANDARD.encode(mac.finalize().into_bytes()))
}

/// A Kraken error code ("EAPI:Invalid key") as a fetch failure.
fn error_of(code: &str) -> FetchError {
    match code {
        "EAPI:Invalid key" | "EAPI:Invalid signature" | PERMISSION_DENIED => {
            FetchError::Sync(REJECTED.into())
        }
        "EAPI:Invalid nonce" => FetchError::Sync(
            "Kraken refused the request nonce. Use an API key dedicated to Picsou, then try again."
                .into(),
        ),
        "EAPI:Rate limit exceeded" | "EGeneral:Too many requests" => {
            FetchError::Sync("Kraken rate-limited the sync. Please try again later.".into())
        }
        other => FetchError::Unexpected(format!("Kraken error {other}")),
    }
}

/// Kraken Earn suffixes: staked (.S), opt-in rewards (.M), parachain (.P), yield-bearing (.B),
/// auto earn (.F).
const EARN_SUFFIXES: [&str; 5] = ["S", "M", "P", "B", "F"];

/// The product and the asset a Balance key stands for: "DOT.S" is STAKING DOT, "XXBT" SPOT BTC.
/// None for a suffix that is neither earn nor .HOLD, such as .T (tokenized assets).
fn position_of(key: &str) -> Option<(Product, String)> {
    let upper = key.trim().to_ascii_uppercase();
    let (base, product) = match upper.split_once('.') {
        Some((base, "HOLD")) => (base.to_owned(), Product::Spot),
        Some((base, suffix)) if EARN_SUFFIXES.contains(&suffix) => {
            (base.to_owned(), Product::Staking)
        }
        Some(_) => return None,
        None => (upper, Product::Spot),
    };
    // ETH2 is Kraken's staked ETH, with or without the .S suffix.
    let (base, product) = if base == "ETH2" {
        ("ETH".to_owned(), Product::Staking)
    } else {
        (base, product)
    };
    let symbol = LEGACY_NAMES
        .iter()
        .find(|(legacy, _)| *legacy == base)
        .map_or(base.clone(), |(_, name)| (*name).to_owned());
    Some((product, symbol))
}

#[async_trait]
impl ExchangePort for Kraken<'_> {
    fn renamed_tickers(&self) -> &'static [(&'static str, &'static str)] {
        RENAMED_TICKERS
    }

    async fn fetch_positions(
        &self,
        credentials: &ExchangeCredentials,
    ) -> Result<Vec<ExchangePosition>, FetchError> {
        let result = self.call(credentials, BALANCE_PATH, None).await?;
        // DOT.S and DOT.P are both staked DOT: one position per (product, asset).
        let mut totals: BTreeMap<(Product, String), Decimal> = BTreeMap::new();
        let mut staked: BTreeMap<String, Decimal> = BTreeMap::new();
        for (key, amount) in &result {
            let amount = json_decimal(Some(amount)).ok().flatten().ok_or_else(|| {
                FetchError::Sync("Kraken returned a balance that is not a number.".into())
            })?;
            if amount <= Decimal::ZERO || key.trim().eq_ignore_ascii_case(FEE_CREDITS) {
                continue;
            }
            let Some(position) = position_of(key) else {
                tracing::warn!("Kraken: skipped balance {key}, not a spot or earn balance");
                continue;
            };
            let auto_earn = key.trim().to_ascii_uppercase().ends_with(".F");
            if position.0 == Product::Staking && !auto_earn {
                let total = staked.entry(position.1.clone()).or_default();
                *total = checked_quantity_sum(ExchangeType::Kraken, *total, amount)?;
            }
            let total = totals.entry(position).or_insert(Decimal::ZERO);
            *total = checked_quantity_sum(ExchangeType::Kraken, *total, amount)?;
        }
        for (symbol, amount) in self.vaults(credentials, &staked).await? {
            totals.insert((Product::Lending, symbol), amount);
        }
        let positions: Vec<ExchangePosition> = totals
            .into_iter()
            .map(|((product, symbol), quantity)| ExchangePosition {
                product,
                ..ExchangePosition::spot(symbol, quantity)
            })
            .collect();
        tracing::info!("Kraken: fetched {} non-zero positions", positions.len());
        Ok(positions)
    }

    async fn test_connection(&self, credentials: &ExchangeCredentials) -> Result<bool, FetchError> {
        // A Sync failure says what to fix (key, permission, nonce): the user sees it as is.
        let balance = self.call(credentials, BALANCE_PATH, None).await;
        match balance.map_err(FetchError::from) {
            Ok(_) => Ok(true),
            Err(FetchError::Unexpected(message)) => {
                tracing::warn!("Kraken connection test failed: {message}");
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn legacy_and_suffixed_names_map_to_the_asset_and_its_product() {
        for (key, product, symbol) in [
            ("XXBT", Product::Spot, "BTC"),
            ("XBT.M", Product::Staking, "BTC"),
            ("XETH", Product::Spot, "ETH"),
            ("ETH2.S", Product::Staking, "ETH"),
            ("ETH2", Product::Staking, "ETH"),
            ("ZCHF", Product::Spot, "CHF"),
            ("XXDG", Product::Spot, "DOGE"),
            ("ZEUR", Product::Spot, "EUR"),
            ("USD.HOLD", Product::Spot, "USD"),
            ("DOT.S", Product::Staking, "DOT"),
            ("KSM.P", Product::Staking, "KSM"),
            ("SOL.B", Product::Staking, "SOL"),
            ("USDC.F", Product::Staking, "USDC"),
            ("SUI", Product::Spot, "SUI"),
            ("XTZ", Product::Spot, "XTZ"),
        ] {
            assert_eq!(
                position_of(key),
                Some((product, symbol.to_owned())),
                "{key}"
            );
        }
    }

    /// Kraken still lists Nano under its pre-rebrand name; the coin's ticker is XNO.
    #[test]
    fn nano_balance_is_reported_as_xno() {
        for key in ["NANO", "nano", "NANO.HOLD"] {
            assert_eq!(
                position_of(key),
                Some((Product::Spot, "XNO".to_owned())),
                "{key}"
            );
        }
    }

    /// A renamed ticker is the one the old balance key now syncs as.
    #[test]
    fn renamed_tickers_are_what_the_old_key_now_reports() {
        for (old, new) in RENAMED_TICKERS {
            assert_eq!(
                position_of(old),
                Some((Product::Spot, (*new).to_owned())),
                "{old}"
            );
        }
    }

    #[test]
    fn tokenized_and_unknown_suffixes_are_not_positions() {
        for key in ["AAPLX.T", "XBT.T", "DOT.X"] {
            assert_eq!(position_of(key), None, "{key}");
        }
    }

    /// Each allocation is (strategy, amount, has a payout), all in ETH. Kraken lists "staking" and
    /// "auto" only.
    #[test]
    fn a_vault_is_what_neither_kraken_nor_the_staked_balance_accounts_for() {
        let strategies = BTreeMap::from([
            ("staking".into(), json!({"lock_type": {"type": "bonded"}})),
            ("auto".into(), json!({"lock_type": {"type": "flex"}})),
        ]);
        let (vault, staking, auto) = (("vault", 5, false), ("staking", 3, true), ("auto", 9, true));
        let retired = ("retired", 2, false);
        for (case, held, staked, expected) in [
            ("a vault alone", vec![vault], 0, 5),
            (
                "next to staking and Auto Earn",
                vec![vault, staking, auto],
                3,
                5,
            ),
            ("Auto Earn without a payout", vec![("auto", 9, false)], 0, 0),
            (
                "staking without a payout",
                vec![("staking", 3, false)],
                3,
                0,
            ),
            ("staking not listed", vec![("retired", 2, true)], 2, 0),
            ("staking with neither", vec![retired], 2, 0),
            (
                "the same next to a vault",
                vec![vault, staking, retired],
                5,
                5,
            ),
            (
                "a reward paid between the reads",
                vec![vault, staking],
                2,
                5,
            ),
        ] {
            let allocations: Vec<Allocation> = held
                .iter()
                .map(|&(strategy, amount, has_payout)| Allocation {
                    strategy: strategy.into(),
                    symbol: "ETH".into(),
                    amount: amount.into(),
                    has_payout,
                })
                .collect();
            let staked = BTreeMap::from([("ETH".into(), staked.into())]);
            let vaults = vaults_of(&allocations, &strategies, &staked).unwrap();
            let amount = vaults.get("ETH").copied().unwrap_or_default();
            assert_eq!(amount, Decimal::from(expected), "{case}");
        }
    }

    /// Kraken's documented example: path, nonce, body and secret give this API-Sign.
    #[test]
    fn signs_like_krakens_documentation() {
        let secret = "kQH5HW/8p1uGOVjbgWA7FunAmGO8lsSUXNsu3eow76sz84Q18fWxnyRzBHCd3pd5nE9qa99HAZtuZuj6F1huXg==";
        let body =
            "nonce=1616492376594&ordertype=limit&pair=XBTUSD&price=37500&type=buy&volume=1.25";
        assert_eq!(
            sign(secret, "/0/private/AddOrder", "1616492376594", body).unwrap(),
            "4/dpxb3iT4tp/ZCVEwSnEsLxx0bqyhLpdfOpc6fn7OR8+UClSV5n9E6aSS8MPtnRfp32bAb0nmbRn6H8ndwLUQ=="
        );
    }

    #[test]
    fn nonces_rise_even_when_the_clock_stands_still() {
        assert_eq!(next_nonce(0, 1_000), 1_000);
        assert_eq!(next_nonce(1_000, 1_000), 1_001);
        assert_eq!(
            next_nonce(1_005, 1_000),
            1_006,
            "a clock set back never repeats one"
        );
        assert_eq!(next_nonce(1_000, 2_000), 2_000);
    }

    #[test]
    fn a_secret_that_is_not_base64_cannot_sign() {
        assert_eq!(sign("not base64!", BALANCE_PATH, "1", "nonce=1"), None);
    }

    #[test]
    fn auth_errors_read_as_a_rejected_key_and_others_as_unexpected() {
        for code in [
            "EAPI:Invalid key",
            "EAPI:Invalid signature",
            "EGeneral:Permission denied",
        ] {
            assert_eq!(error_of(code), FetchError::Sync(REJECTED.into()));
        }
        assert!(matches!(
            error_of("EService:Unavailable"),
            FetchError::Unexpected(_)
        ));
    }
}
