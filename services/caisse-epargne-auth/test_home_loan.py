"""Home loans (`6/13`): synthesis kind, BPCE detail parsing and the fetch path.

The detail payload is invented, with the key structure observed live on
2026-10-25 (`GET /bapi/loan/v1/loans/{entityCode}-{contractId.id}`).
"""

import copy
import unittest
import urllib.parse
from datetime import date
from decimal import Decimal
from unittest.mock import AsyncMock, call, patch

import httpx

from bpce import accounts_parser
from bpce import fetcher
import main
from bpce import replay
from bpce.accounts_parser import ParseError, parse_home_loan_detail
from test_fetcher import ALL_IDS, FIXTURES, LOAN_ID, SECRET_TOKEN, TODAY, FakeCE, loan_token_provider

HOME_TOKEN = "home-loan-access-token-secret-HHHH"
HOME_HOST = "www.rs-ext-bad-me.bpce.fr"

DETAIL = {
    "loan": {
        "contractCharacteristic": {
            "subscriptionDate": "2022-05-02",
            "firstPayoutDate": "2022-05-10",
            "loanType": {"code": "7", "label": "PRET A TAUX FIXE"},
        },
        "directDebitAccount": {"bic": None, "iban": None, "label": "FAKE COMPTE"},
        "financialInformation": {
            "amountBorrowed": {"currencyCode": "EUR", "value": 200000.0},
            "duration": 240,
            "nextDuedateRate": 1.2,
            "nextDuedateAmount": {"currencyCode": "EUR", "value": 937.74},
            "lastDuedate": "2042-06-05",
            "outstandingCapital": {"currencyCode": "EUR", "value": 150000.0},
            "nextDuedateDate": "2026-11-05",
            "remainingDuedateNumber": 188,
            "periodicityType": {"code": "X", "label": "MENSUELLE"},
        },
    }
}


def detail() -> dict:
    return copy.deepcopy(DETAIL)


def home_synthesis() -> dict:
    synth = copy.deepcopy(FIXTURES["synthesis_products"])
    for item in synth["items"]:
        if item["identity"]["productFamilyPFM"]["code"] == "6":
            item["identity"]["subProductFamilyPFM"]["code"] = "13"
    return synth


class HomeLoanSynthesisTest(unittest.TestCase):
    def test_a_home_loan_is_a_loan_read_from_the_home_loan_app(self):
        accounts, unsupported = accounts_parser._parse_synthesis(home_synthesis())

        [loan] = [a for a in accounts if a["kind"] == "LOAN"]
        self.assertEqual((loan["externalId"], loan["loanProduct"], loan["loanEntityCode"]), (LOAN_ID, "HOME", "00000"))
        self.assertNotIn(LOAN_ID, [u["externalId"] for u in unsupported])

    def test_a_personal_loan_keeps_its_own_app(self):
        accounts, _ = accounts_parser._parse_synthesis(copy.deepcopy(FIXTURES["synthesis_products"]))

        [loan] = [a for a in accounts if a["kind"] == "LOAN"]
        self.assertEqual(loan["loanProduct"], "PERSONAL")


class HomeLoanDetailTest(unittest.TestCase):
    def test_fixture_gives_the_loan_fields(self):
        self.assertEqual(
            parse_home_loan_detail(detail()),
            {
                "borrowedAmount": Decimal("200000.0"),
                "interestRate": Decimal("0.012"),
                "monthlyPayment": Decimal("937.74"),
                # 200 000 at 1.2 % over 240 months: annuity 937.74, so no insurance.
                "insuranceMonthly": Decimal("0.00"),
                "signatureDate": date(2022, 5, 2),
                # 240 installments ending 2042-06-05: the first is 239 months before.
                "firstDueDate": date(2022, 7, 5),
                "lastDueDate": date(2042, 6, 5),
                "durationMonths": 240,
                "linkedIban": None,
                "bank": {
                    "nextDueDate": date(2026, 11, 5),
                    "remainingInstallments": 188,
                    "periodicity": "MENSUELLE",
                    "outstandingCapital": Decimal("150000.0"),
                    "loanType": "PRET A TAUX FIXE",
                    "firstPayoutDate": date(2022, 5, 10),
                },
            },
        )

    def test_zero_is_a_figure_and_an_unusable_one_is_unknown(self):
        d = detail()
        money = d["loan"]["financialInformation"]
        money["outstandingCapital"]["value"] = 0
        money["remainingDuedateNumber"] = 0
        bank = parse_home_loan_detail(d)["bank"]
        self.assertEqual((bank["outstandingCapital"], bank["remainingInstallments"]), (Decimal(0), 0))

        for outstanding, remaining in (
            (None, None),
            ({"currencyCode": "EUR", "value": None}, True),
            ({"currencyCode": "EUR", "value": -1}, -1),
            ({"currencyCode": "USD", "value": 5}, "12"),
        ):
            with self.subTest(outstanding=outstanding, remaining=remaining):
                money["outstandingCapital"], money["remainingDuedateNumber"] = outstanding, remaining
                bank = parse_home_loan_detail(d)["bank"]
                self.assertEqual((bank["outstandingCapital"], bank["remainingInstallments"]), (None, None))

    def test_the_loan_survives_without_any_of_the_informative_fields(self):
        d = detail()
        for field in ("outstandingCapital", "nextDuedateDate", "remainingDuedateNumber", "periodicityType"):
            del d["loan"]["financialInformation"][field]
        d["loan"]["contractCharacteristic"].update(loanType="AUTRE PRET", firstPayoutDate="soon")

        parsed = parse_home_loan_detail(d)

        self.assertEqual(parsed["bank"].pop("loanType"), "AUTRE PRET")
        self.assertEqual(set(parsed["bank"].values()), {None})
        self.assertEqual(parsed["insuranceMonthly"], Decimal("0.00"))

    def test_only_words_that_say_so_rule_out_monthly_payments(self):
        for periodicity, monthly in (
            ("TRIMESTRIELLE", False), ({"code": "9", "label": "Annuelle"}, False), ("M", True), ({"code": "9"}, True)
        ):
            with self.subTest(periodicity=periodicity):
                d = detail()
                d["loan"]["financialInformation"]["periodicityType"] = periodicity
                self.assertEqual(parse_home_loan_detail(d)["insuranceMonthly"], Decimal(0) if monthly else None)

    def test_a_loan_type_never_changes_the_terms(self):
        d = detail()
        d["loan"]["contractCharacteristic"]["loanType"]["label"] = "PRET A TAUX ZERO"
        renamed, usual = parse_home_loan_detail(d), parse_home_loan_detail(detail())
        self.assertEqual(renamed.pop("bank")["loanType"], "PRET A TAUX ZERO")
        usual.pop("bank")
        self.assertEqual(renamed, usual)

    def assert_unverified_difference(self, payload, expected):
        parsed = parse_home_loan_detail(payload)
        # Keep the precision regressions without labelling the difference as insurance.
        self.assertEqual(accounts_parser._payment_difference(
            parsed["borrowedAmount"], parsed["interestRate"], parsed["durationMonths"], parsed["monthlyPayment"]
        ), Decimal(expected))
        self.assertIsNone(parsed["insuranceMonthly"])

    def test_an_installment_above_the_annuity_need_not_include_insurance(self):
        d = detail()
        d["loan"]["financialInformation"]["nextDuedateAmount"]["value"] = 977.74

        self.assert_unverified_difference(d, "40.00")

    def test_a_cent_of_rounding_either_way_keeps_the_level_schedule(self):
        for payment, expected in ((937.72, None), (937.73, Decimal(0)), (937.75, Decimal(0)), (937.76, None)):
            with self.subTest(payment=payment):
                data = detail()
                data["loan"]["financialInformation"]["nextDuedateAmount"]["value"] = payment
                self.assertEqual(parse_home_loan_detail(data)["insuranceMonthly"], expected)

    def test_even_a_small_excess_may_be_a_step(self):
        d = detail()
        d["loan"]["financialInformation"]["nextDuedateAmount"]["value"] = 942.74

        self.assert_unverified_difference(d, "5.00")

    def test_an_installment_below_the_annuity_gives_no_insurance(self):
        d = detail()
        d["loan"]["financialInformation"]["nextDuedateAmount"]["value"] = 900.0

        self.assertIsNone(parse_home_loan_detail(d)["insuranceMonthly"])

    def test_an_amount_too_large_to_quantize_is_refused(self):
        d = detail()
        d["loan"]["financialInformation"]["amountBorrowed"]["value"] = 1e30

        with self.assertRaises(ParseError) as caught:
            parse_home_loan_detail(d)
        self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)

    def test_a_duration_of_fifty_years_is_accepted(self):
        d = detail()
        d["loan"]["contractCharacteristic"]["subscriptionDate"] = "1990-01-01"
        d["loan"]["financialInformation"]["duration"] = 600

        loan = parse_home_loan_detail(d)

        self.assertEqual(loan["durationMonths"], 600)
        # 600 installments ending 2042-06-05: the first is 599 months before.
        self.assertEqual(loan["firstDueDate"], date(1992, 7, 5))

    def test_a_duration_above_fifty_years_is_refused(self):
        # Signed early enough that 601 months stays after the subscription: only the cap refuses it.
        d = detail()
        d["loan"]["contractCharacteristic"]["subscriptionDate"] = "1990-01-01"
        d["loan"]["financialInformation"]["duration"] = 601

        with self.assertRaises(ParseError) as caught:
            parse_home_loan_detail(d)
        self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)

    def test_the_first_due_date_keeps_to_the_end_of_a_short_month(self):
        d = detail()
        d["loan"]["financialInformation"]["lastDuedate"] = "2042-05-31"
        d["loan"]["financialInformation"]["duration"] = 4

        self.assertEqual(parse_home_loan_detail(d)["firstDueDate"], date(2042, 2, 28))

    def test_a_missing_or_odd_field_is_refused(self):
        for path, value in (
            (("financialInformation", "amountBorrowed"), None),
            (("financialInformation", "duration"), 0),
            (("financialInformation", "nextDuedateRate"), 120),
            (("financialInformation", "lastDuedate"), "05/06/2042"),
            (("contractCharacteristic", "subscriptionDate"), None),
        ):
            with self.subTest(path=path):
                d = detail()
                d["loan"][path[0]][path[1]] = value
                with self.assertRaises(ParseError) as caught:
                    parse_home_loan_detail(d)
                self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)

    def test_only_the_next_payment_can_be_zero(self):
        for field, amount in (("amountBorrowed", 0), ("nextDuedateAmount", -1), ("nextDuedateAmount", None)):
            with self.subTest(field=field, amount=amount):
                d = detail()
                d["loan"]["financialInformation"][field]["value"] = amount
                with self.assertRaises(ParseError):
                    parse_home_loan_detail(d)

    def test_an_amount_in_another_currency_is_refused(self):
        for field in ("amountBorrowed", "nextDuedateAmount"):
            with self.subTest(field=field):
                d = detail()
                d["loan"]["financialInformation"][field]["currencyCode"] = "CHF"
                with self.assertRaises(ParseError) as caught:
                    parse_home_loan_detail(d)
                self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)

    def test_an_amount_beyond_decimal_precision_is_refused(self):
        d = detail()
        d["loan"]["financialInformation"]["amountBorrowed"]["value"] = 10**30

        with self.assertRaises(ParseError) as caught:
            parse_home_loan_detail(d)
        self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)

    def test_a_duration_reaching_before_year_one_is_refused(self):
        # Within the cap, but counted back from a last due date in the year 40.
        d = detail()
        d["loan"]["contractCharacteristic"]["subscriptionDate"] = "0001-01-01"
        d["loan"]["financialInformation"]["lastDuedate"] = "0040-06-05"
        d["loan"]["financialInformation"]["duration"] = 600

        with self.assertRaises(ParseError) as caught:
            parse_home_loan_detail(d)
        self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)

    def test_a_duration_far_above_the_cap_is_refused(self):
        d = detail()
        d["loan"]["financialInformation"]["duration"] = 10**30

        with self.assertRaises(ParseError) as caught:
            parse_home_loan_detail(d)
        self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)

    def test_a_tiny_rate_keeps_the_zero_rate_difference(self):
        # 200 000 / 240 rounds to 833.33, leaving 104.41 of the 937.74 payment.
        for rate in (0, 1e-24, 1e-30, 1e-56, 1e-100, 5e-324):
            with self.subTest(rate=rate):
                tiny = detail()
                tiny["loan"]["financialInformation"]["nextDuedateRate"] = rate

                self.assert_unverified_difference(tiny, "104.41")

    def test_tiny_rates_round_the_annuity_at_half_cent_boundaries(self):
        for borrowed, duration, expected in (
            (250.005, 1, "29.99"),
            (750.015, 3, "29.99"),
            (12000.23, 48, "30.00"),
            (12000.24, 48, "29.99"),
            (12000.25, 48, "29.99"),
            (12250.245, 49, "29.99"),
        ):
            for rate in (0, 1e-24, 1e-30, 1e-56, 2e-100, 5e-324):
                with self.subTest(borrowed=borrowed, duration=duration, rate=rate):
                    d = detail()
                    money = d["loan"]["financialInformation"]
                    money["amountBorrowed"]["value"] = borrowed
                    money["duration"] = duration
                    money["nextDuedateRate"] = rate
                    money["nextDuedateAmount"]["value"] = 280

                    self.assert_unverified_difference(d, expected)

    def test_annuity_rounding_at_an_exact_half_cent(self):
        # At 12 % over two months, 100.50 gives an exact annuity of 10201/200 = 51.005.
        for borrowed, expected in (
            (100.49999999999999, "29.00"),
            (100.50, "28.99"),
            (100.50000000000001, "28.99"),
        ):
            with self.subTest(borrowed=borrowed):
                d = detail()
                money = d["loan"]["financialInformation"]
                money["amountBorrowed"]["value"] = borrowed
                money["duration"] = 2
                money["nextDuedateRate"] = 12
                money["nextDuedateAmount"]["value"] = 80

                self.assert_unverified_difference(d, expected)

    def test_a_first_due_date_before_the_subscription_is_refused(self):
        d = detail()
        d["loan"]["contractCharacteristic"]["subscriptionDate"] = "2023-01-02"

        with self.assertRaises(ParseError) as caught:
            parse_home_loan_detail(d)
        self.assertEqual(caught.exception.code, accounts_parser.INVALID_LOAN_DETAIL)


class HomeLoanFetchTest(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.ce = FakeCE(synth=home_synthesis())
        self.home_requests: list[httpx.Request] = []

    def handle(self, request: httpx.Request) -> httpx.Response:
        if request.url.host == HOME_HOST:
            self.home_requests.append(request)
            return httpx.Response(200, json=detail())
        return self.ce.handle(request)

    async def fetch(self, **kwargs) -> dict:
        return await fetcher.fetch_import(main.SITE,
            SECRET_TOKEN, transport=httpx.MockTransport(self.handle), today=TODAY, **kwargs
        )

    async def test_the_detail_is_read_on_the_bpce_host_with_the_home_loan_token(self):
        personal: list = []
        home: list = []

        result = await self.fetch(
            loan_token=loan_token_provider(personal),
            home_loan_token=self.home_token(home),
        )

        [request] = self.home_requests
        self.assertEqual(request.url.path, "/bapi/loan/v1/loans/00000-00000000000015")
        self.assertEqual(request.headers["Authorization"], f"Bearer {HOME_TOKEN}")
        self.assertEqual((len(home), personal, self.ce.loan_requests()), (1, [], []))
        loan = {a["externalId"]: a for a in result["accounts"]}[LOAN_ID]["loan"]
        self.assertEqual((loan["firstDueDate"], loan["linkedIban"]), ("2022-07-05", None))
        self.assertEqual(loan["bank"], {
            "nextDueDate": "2026-11-05",
            "remainingInstallments": 188,
            "periodicity": "MENSUELLE",
            "outstandingCapital": "150000.0",
            "loanType": "PRET A TAUX FIXE",
            "firstPayoutDate": "2022-05-10",
        })

    async def test_deferred_and_stepped_payments_keep_the_account_without_a_schedule(self):
        for payment in (0, 900, 1050):
            with self.subTest(payment=payment):
                data = detail()
                money = data["loan"]["financialInformation"]
                money["nextDuedateAmount"]["value"] = payment
                if payment == 0:
                    money["nextDuedateRate"] = 0

                def respond(request):
                    if request.url.host == HOME_HOST:
                        return httpx.Response(200, json=data)
                    return self.ce.handle(request)

                result = await fetcher.fetch_import(
                    main.SITE, SECRET_TOKEN, transport=httpx.MockTransport(respond), today=TODAY,
                    loan_token=loan_token_provider([]), home_loan_token=self.home_token([]),
                )
                loan = next(a["loan"] for a in result["accounts"] if a["externalId"] == LOAN_ID)
                self.assertEqual(Decimal(loan["monthlyPayment"]), payment)
                self.assertTrue(loan["scheduleUnavailable"])
                self.assertIsNone(loan["insuranceMonthly"])

    async def test_a_refused_home_loan_token_leaves_only_the_loan_unavailable(self):
        result = await self.fetch(
            loan_token=loan_token_provider([]),
            home_loan_token=self.home_token([], raises=replay.UpstreamError("refused")),
        )

        self.assertIn(LOAN_ID, [u["externalId"] for u in result["unavailable"]])
        self.assertNotIn(LOAN_ID, [a["externalId"] for a in result["accounts"]])
        self.assertTrue(result["accounts"])
        self.assertEqual(self.home_requests, [])

    async def test_a_401_on_the_home_loan_detail_leaves_only_the_loan_unavailable(self):
        def refuse(request: httpx.Request) -> httpx.Response:
            if request.url.host == HOME_HOST:
                self.home_requests.append(request)
                return httpx.Response(401)
            return self.ce.handle(request)

        result = await fetcher.fetch_import(main.SITE,
            SECRET_TOKEN, transport=httpx.MockTransport(refuse), today=TODAY,
            loan_token=loan_token_provider([]), home_loan_token=self.home_token([]),
        )

        self.assertEqual(len(self.home_requests), 1)
        self.assertEqual(
            [(u["externalId"], u["code"]) for u in result["unavailable"]],
            [(LOAN_ID, fetcher.UpstreamUnavailable.code)],
        )
        self.assertNotIn(LOAN_ID, [a["externalId"] for a in result["accounts"]])
        self.assertTrue(result["accounts"])

    async def test_an_oversized_duration_leaves_only_the_loan_unavailable(self):
        invalid = detail()
        invalid["loan"]["contractCharacteristic"]["subscriptionDate"] = "1990-01-01"
        invalid["loan"]["financialInformation"]["duration"] = 10**30

        def answer(request: httpx.Request) -> httpx.Response:
            if request.url.host == HOME_HOST:
                return httpx.Response(200, json=invalid)
            return self.ce.handle(request)

        result = await fetcher.fetch_import(main.SITE,
            SECRET_TOKEN, transport=httpx.MockTransport(answer), today=TODAY,
            loan_token=loan_token_provider([]), home_loan_token=self.home_token([]),
        )

        self.assertEqual(
            [(u["externalId"], u["code"]) for u in result["unavailable"]],
            [(LOAN_ID, accounts_parser.INVALID_LOAN_DETAIL)],
        )
        self.assertEqual(
            {a["externalId"] for a in result["accounts"]}, ALL_IDS - {LOAN_ID},
        )

    async def test_a_first_due_date_before_year_one_leaves_only_the_loan_unavailable(self):
        # Within the cap, but counted back from a last due date in the year 40.
        invalid = detail()
        invalid["loan"]["contractCharacteristic"]["subscriptionDate"] = "0001-01-01"
        invalid["loan"]["financialInformation"]["lastDuedate"] = "0040-06-05"
        invalid["loan"]["financialInformation"]["duration"] = 600

        def answer(request: httpx.Request) -> httpx.Response:
            if request.url.host == HOME_HOST:
                return httpx.Response(200, json=invalid)
            return self.ce.handle(request)

        result = await fetcher.fetch_import(main.SITE,
            SECRET_TOKEN, transport=httpx.MockTransport(answer), today=TODAY,
            loan_token=loan_token_provider([]), home_loan_token=self.home_token([]),
        )

        self.assertEqual(
            [(u["externalId"], u["code"]) for u in result["unavailable"]],
            [(LOAN_ID, accounts_parser.INVALID_LOAN_DETAIL)],
        )
        self.assertEqual(
            {a["externalId"] for a in result["accounts"]}, ALL_IDS - {LOAN_ID},
        )

    async def test_a_home_loan_token_refused_as_expired_leaves_only_the_loan_unavailable(self):
        result = await self.fetch(
            loan_token=loan_token_provider([]),
            home_loan_token=self.home_token([], raises=replay.SessionExpired("refused")),
        )

        self.assertEqual(self.home_requests, [])
        self.assertEqual(
            [(u["externalId"], u["code"]) for u in result["unavailable"]],
            [(LOAN_ID, fetcher.UpstreamUnavailable.code)],
        )
        self.assertNotIn(LOAN_ID, [a["externalId"] for a in result["accounts"]])
        self.assertTrue(result["accounts"])

    @staticmethod
    def home_token(calls: list, *, raises: Exception | None = None):
        async def provide() -> str:
            calls.append(1)
            if raises is not None:
                raise raises
            return HOME_TOKEN

        return provide


class HomeLoanMainWiringTest(unittest.IsolatedAsyncioTestCase):
    async def run_fetch_once(self, awaits_home_token: bool):
        tokens = {
            replay.MAIN_CHAIN: "synthetic-main-token",
            main.HOME_LOAN_CHAIN: "synthetic-home-loan-token",
        }
        seen: list = []

        async def get(_state, *, chain=replay.MAIN_CHAIN, **_kwargs):
            return replay.TokenResult(tokens[chain], 267)

        async def fetch(site, access_token, **kwargs):
            self.assertIs(site, main.SITE)
            self.assertEqual(access_token, "synthetic-main-token")
            if awaits_home_token:
                seen.append(await kwargs["home_loan_token"]())
            return {"accounts": []}

        with patch.object(main._token_cache, "get", AsyncMock(side_effect=get)) as cache, \
             patch.object(fetcher, "fetch_import", AsyncMock(side_effect=fetch)):
            await main._account_read("synthetic-state").fetch_once()
        return cache, seen

    async def test_the_home_loan_token_is_minted_on_the_bpce_chain(self):
        cache, seen = await self.run_fetch_once(awaits_home_token=True)

        self.assertEqual(seen, ["synthetic-home-loan-token"])
        self.assertIn(
            call(
                "synthetic-state",
                authorize_url=main.SITE.home_loan.authorize_url,
                token_url=main.SITE.home_loan.token_url,
                chain=main.HOME_LOAN_CHAIN,
                transport=main._TRANSPORT,
            ),
            cache.await_args_list,
        )
        for url in (main.SITE.home_loan.authorize_url, main.SITE.home_loan.token_url):
            with self.subTest(url=url):
                self.assertTrue(replay.is_allowed_url(main.SITE, url))
                self.assertIn(urllib.parse.urlsplit(url).hostname, main.SITE.extra_hosts)

    async def test_no_home_loan_does_not_mint_a_home_loan_token(self):
        cache, _ = await self.run_fetch_once(awaits_home_token=False)

        self.assertEqual(cache.await_count, 1)
        self.assertTrue(all(c.kwargs.get("chain") is not main.HOME_LOAN_CHAIN for c in cache.await_args_list))


class BpceHostsTest(unittest.TestCase):
    def test_only_the_two_home_loan_hosts_of_bpce_are_allowed(self):
        self.assertTrue(replay.is_allowed_url(main.SITE, "https://www.as-ext-bad-me.bpce.fr/api/oauth/v2/token"))
        self.assertTrue(replay.is_allowed_url(main.SITE, "https://www.rs-ext-bad-me.bpce.fr/bapi/loan/v1/loans/x"))
        for url in (
            "https://www.bpce.fr/",
            "https://evil.rs-ext-bad-me.bpce.fr/",
            "http://www.rs-ext-bad-me.bpce.fr/",
            "https://www.rs-ext-bad-me.bpce.fr.evil.fr/",
        ):
            with self.subTest(url=url):
                self.assertFalse(replay.is_allowed_url(main.SITE, url))


if __name__ == "__main__":
    unittest.main()
