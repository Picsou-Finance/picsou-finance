//! The XTB sidecar calls, the validation of a portfolio (all or nothing) and its write over the
//! member's accounts. The sign-in is in [`super::login`].

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;

use super::login;
use crate::AppState;
use crate::connectors::sidecar::portfolio::{self, PortfolioAccount};
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{
    JobError, JobResult, SessionStatusResponse, SidecarClient, SidecarHttp, SidecarSession,
    SyncError, SyncJob, SyncStrategy, SyncTemplate,
};
use crate::db::DbHandle;
use crate::error::AppResult;
use crate::ledger::accounts;
use crate::ledger::model::{AccountType, HoldingDraft};
use crate::ledger::prices::prefetch_rates;
use crate::ledger::providers::XTB as PROVIDER;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sync_values::{limit, sum_complete};

pub(super) const BANK: SidecarBank = SidecarBank::Xtb;
const ACCOUNTS_TIMEOUT: Duration = Duration::from_secs(90);

pub(super) fn status_of(session: &SidecarSession) -> SessionStatusResponse {
    SessionStatusResponse {
        credentials_remembered: Some(session.encrypted_credentials.is_some()),
        ..SessionStatusResponse::of(session)
    }
}

pub(super) fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired)
}

pub(super) fn http(state: &AppState) -> SidecarHttp {
    SidecarHttp::new(state, BANK.service_name(), BANK.label())
}

pub(super) fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Kind {
    Trading,
    Pea,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PositionData {
    symbol: String,
    name: String,
    quantity: Decimal,
    /// In the currency the instrument is quoted in, like `price`.
    average_open_price: Decimal,
    price: Decimal,
    /// In the currency of the account.
    market_value: Decimal,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountData {
    external_id: String,
    kind: Kind,
    currency: String,
    total_value: Decimal,
    cash: Decimal,
    positions: Vec<PositionData>,
    snapshot_complete: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct PreparedPosition {
    ticker: String,
    name: String,
    quantity: Decimal,
    value_eur: Decimal,
    cost_eur: Option<Decimal>,
}

pub struct PreparedAccount {
    external_id: String,
    name: String,
    account_type: AccountType,
    balance_eur: Decimal,
    cash_eur: Decimal,
    positions: Vec<PreparedPosition>,
}

impl PreparedAccount {
    fn is_empty(&self) -> bool {
        self.balance_eur.is_zero() && self.cash_eur.is_zero() && self.positions.is_empty()
    }

    /// Cash plus each line's cost; the balance itself as soon as one line has none.
    fn invested_eur(&self) -> Decimal {
        self.positions
            .iter()
            .map(|p| p.cost_eur)
            .sum::<Option<Decimal>>()
            .map_or(self.balance_eur, |cost| self.cash_eur + cost)
    }
}

async fn fetch_accounts(state: &AppState, ticket: &str) -> JobResult<Vec<AccountData>> {
    Ok(client(state)
        .post_for_list(
            "/accounts",
            &json!({ "sessionState": ticket }),
            ACCOUNTS_TIMEOUT,
            "Could not fetch the XTB portfolio",
            SidecarErrorCode::PortfolioIncomplete,
            "XTB returned no account",
        )
        .await?)
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Vec<PreparedAccount>;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Vec<PreparedAccount>> {
        let first = job
            .read_snapshot(state, || fetch_accounts(state, &job.plain_state))
            .await;
        let fetched = match first {
            Err(JobError::Sync(e))
                if template().code_of(&e) == SidecarErrorCode::SessionExpired =>
            {
                // Once per run, never a loop: a second refusal ends it.
                let ticket = login::sign_in_again(state, job).await?;
                fetch_accounts(state, &ticket).await?
            }
            other => other?,
        };
        let rates = euro_rates(state, &fetched).await?;
        Ok(prepare_accounts(fetched, &rates)?)
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Vec<PreparedAccount>,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        for account in prepared {
            write_account(state, conn, account, job.member_id, synced_at).await?;
        }
        Ok(())
    }

    fn describe(&self, prepared: &Vec<PreparedAccount>) -> String {
        format!("accounts={}", prepared.len())
    }

    /// XTB may lock the login: a refused password is not typed again by every scheduled sync.
    async fn on_failure(
        &self,
        _conn: &mut DbHandle<'_>,
        session: &mut SidecarSession,
        code: SidecarErrorCode,
    ) -> JobResult<()> {
        if code == SidecarErrorCode::InvalidCredentials {
            session.encrypted_credentials = None;
        }
        Ok(())
    }
}

fn invalid(message: &str) -> SyncError {
    error(SidecarErrorCode::InvalidData, message)
}

/// EUR per unit of each account currency. A missing rate stops the import: a foreign amount
/// written as euros would be a wrong balance.
async fn euro_rates(
    state: &AppState,
    accounts: &[AccountData],
) -> Result<HashMap<String, Decimal>, SyncError> {
    let prices = &*state.ledger.prices;
    let mut rates = HashMap::from([("EUR".to_owned(), Decimal::ONE)]);
    let foreign: HashSet<&str> = accounts
        .iter()
        .map(|a| a.currency.as_str())
        .filter(|c| *c != "EUR")
        .collect();
    prefetch_rates(prices, state.clock.today(), foreign.iter().copied()).await;
    for currency in foreign {
        let rate = prices
            .fx_rate_eur(currency)
            .await
            .filter(|r| *r > Decimal::ZERO)
            .ok_or_else(|| {
                error(
                    SidecarErrorCode::UpstreamUnavailable,
                    "No euro rate for the currency of an XTB account",
                )
            })?;
        rates.insert(currency.to_owned(), rate);
    }
    Ok(rates)
}

fn prepare_accounts(
    fetched: Vec<AccountData>,
    rates: &HashMap<String, Decimal>,
) -> Result<Vec<PreparedAccount>, SyncError> {
    let mut seen = HashSet::new();
    fetched
        .into_iter()
        .map(|account| {
            if !account.snapshot_complete {
                return Err(error(
                    SidecarErrorCode::PortfolioIncomplete,
                    "XTB returned an incomplete portfolio",
                ));
            }
            let number = account.external_id.strip_prefix(BANK.id_prefix());
            if number.is_none_or(|n| n.trim().is_empty())
                || account.external_id.len() > 100
                || !seen.insert(account.external_id.clone())
            {
                return Err(invalid("XTB returned an invalid account identifier"));
            }
            let rate = *rates
                .get(&account.currency)
                .ok_or_else(|| invalid("XTB returned an invalid account currency"))?;
            let (name, account_type) = match (account.kind, account.currency.as_str()) {
                (Kind::Pea, _) => ("PEA XTB".to_owned(), AccountType::Pea),
                (Kind::Trading, "EUR") => ("XTB".to_owned(), AccountType::CompteTitres),
                (Kind::Trading, currency) => (format!("XTB {currency}"), AccountType::CompteTitres),
            };
            Ok(PreparedAccount {
                name,
                account_type,
                balance_eur: to_eur(account.total_value, rate)?,
                cash_eur: to_eur(account.cash, rate)?,
                positions: prepare_positions(account.positions, rate)?,
                external_id: account.external_id,
            })
        })
        .collect()
}

fn to_eur(amount: Decimal, rate: Decimal) -> Result<Decimal, SyncError> {
    amount
        .checked_mul(rate)
        .ok_or_else(|| invalid("XTB returned an amount out of range"))
}

fn prepare_positions(
    raw: Vec<PositionData>,
    rate: Decimal,
) -> Result<Vec<PreparedPosition>, SyncError> {
    let mut positions: Vec<PreparedPosition> = Vec::with_capacity(raw.len());
    for position in raw {
        let ticker = market_ticker(&position.symbol);
        if position.quantity <= Decimal::ZERO || ticker.is_empty() || ticker.len() > 30 {
            return Err(invalid("XTB returned an invalid position"));
        }
        let value_eur = to_eur(position.market_value, rate)?;
        // Both prices are in the instrument's currency: their ratio needs no exchange rate.
        let cost_eur = position
            .average_open_price
            .checked_div(position.price)
            .and_then(|ratio| ratio.checked_mul(value_eur));
        match positions.iter_mut().find(|p| p.ticker == ticker) {
            Some(same) => {
                same.quantity += position.quantity;
                same.value_eur += value_eur;
                same.cost_eur = sum_complete(same.cost_eur, cost_eur);
            }
            None => positions.push(PreparedPosition {
                name: limit(Some(&position.name), 100, &ticker),
                ticker,
                quantity: position.quantity,
                value_eur,
                cost_eur,
            }),
        }
    }
    Ok(positions)
}

/// XTB suffixes a symbol with the country of its exchange, where the price sources name the
/// exchange. XTB gives no ISIN, so an exchange missing here keeps XTB's symbol and XTB's price.
const EXCHANGES: &[(&str, &str)] = &[
    ("BE", ".BR"),
    ("CH", ".SW"),
    ("CZ", ".PR"),
    ("DE", ".DE"),
    ("DK", ".CO"),
    ("ES", ".MC"),
    ("FI", ".HE"),
    ("FR", ".PA"),
    ("IT", ".MI"),
    ("NL", ".AS"),
    ("NO", ".OL"),
    ("PL", ".WA"),
    ("PT", ".LS"),
    ("SE", ".ST"),
    ("UK", ".L"),
    ("US", ""),
];

fn market_ticker(symbol: &str) -> String {
    let symbol = symbol.trim().to_uppercase();
    symbol
        .rsplit_once('.')
        .and_then(|(ticker, country)| {
            let (_, suffix) = EXCHANGES.iter().find(|(code, _)| *code == country)?;
            Some(format!("{ticker}{suffix}"))
        })
        .unwrap_or(symbol)
}

async fn write_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &PreparedAccount,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    // XTB opens a trading account with every PEA. One that never held anything is not imported.
    if data.is_empty()
        && accounts::find_by_external_id_and_member(&mut *conn, &data.external_id, member_id)
            .await?
            .is_none()
    {
        return Ok(());
    }
    let drafts: Vec<HoldingDraft> = data
        .positions
        .iter()
        .map(|p| HoldingDraft {
            ticker: p.ticker.clone(),
            name: Some(p.name.clone()),
            quantity: p.quantity,
            average_buy_in: p.cost_eur.map(|cost| (cost / p.quantity).round_dp(8)),
            current_price: Some((p.value_eur / p.quantity).round_dp(8)),
            quote_currency: Some("EUR".to_owned()),
            provider_value_eur: Some(p.value_eur),
            provider_pnl_eur: p.cost_eur.map(|cost| p.value_eur - cost),
            last_synced_at: Some(synced_at),
            ..HoldingDraft::default()
        })
        .collect();
    let account = PortfolioAccount {
        external_id: &data.external_id,
        name: &data.name,
        account_type: data.account_type,
        provider: PROVIDER,
        color: if data.account_type == AccountType::Pea {
            "#10b981"
        } else {
            "#3b82f6"
        },
        balance_eur: data.balance_eur,
        cash_balance: Some(data.cash_eur),
        invested_eur: data.invested_eur(),
    };
    portfolio::write(state, conn, member_id, &account, &drafts, synced_at).await?;
    Ok(())
}

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(status_of(&template().queue(state, member_id, false).await?))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(match template().find(state, member_id).await? {
        Some(found) => status_of(&found),
        None => SessionStatusResponse {
            credentials_remembered: Some(false),
            ..SessionStatusResponse::inactive()
        },
    })
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_take_the_exchange_suffix_the_price_sources_use() {
        for (symbol, ticker) in [
            ("AIR.FR", "AIR.PA"),
            ("vwce.de", "VWCE.DE"),
            ("AAPL.US", "AAPL"),
            ("ABC.XX", "ABC.XX"),
            ("GOLD", "GOLD"),
        ] {
            assert_eq!(market_ticker(symbol), ticker);
        }
    }

    fn position(symbol: &str, open: i64, price: i64, value: i64) -> PositionData {
        PositionData {
            symbol: symbol.to_owned(),
            name: "Example".to_owned(),
            quantity: Decimal::TWO,
            average_open_price: open.into(),
            price: price.into(),
            market_value: value.into(),
        }
    }

    #[test]
    fn a_foreign_account_is_written_in_euros() {
        let account = AccountData {
            external_id: "xtb_1".to_owned(),
            kind: Kind::Trading,
            currency: "USD".to_owned(),
            total_value: 300.into(),
            cash: 100.into(),
            // Quoted in pence, valued in dollars: the cost follows the ratio of the two prices.
            positions: vec![position("ABC.UK", 5000, 10000, 200)],
            snapshot_complete: true,
        };
        let rates = HashMap::from([("USD".to_owned(), Decimal::new(5, 1))]);

        let prepared = prepare_accounts(vec![account], &rates).expect("prepared");

        assert_eq!(prepared[0].name, "XTB USD");
        assert_eq!(prepared[0].balance_eur, Decimal::from(150));
        assert_eq!(prepared[0].cash_eur, Decimal::from(50));
        assert_eq!(prepared[0].positions[0].value_eur, Decimal::from(100));
        assert_eq!(prepared[0].positions[0].cost_eur, Some(Decimal::from(50)));
        assert_eq!(prepared[0].invested_eur(), Decimal::from(100));
    }

    #[test]
    fn a_position_without_a_price_has_no_cost() {
        let prepared = prepare_positions(
            vec![position("ABC.FR", 10, 0, 0), position("ABC.FR", 10, 10, 20)],
            Decimal::ONE,
        )
        .expect("prepared");

        assert_eq!(prepared.len(), 1, "one line per ticker");
        assert_eq!(prepared[0].quantity, Decimal::from(4));
        assert_eq!(prepared[0].cost_eur, None);
    }
}
