- **Société Générale: life insurance (#1141).** The Société Générale connector now imports Sogecap
  life-insurance contracts (`ASSURANCE_VIE`) with their supports, modelling euro funds in `1 EUR`
  units (matching CORUM Life). When Sogecap valuation details are temporarily unavailable, the
  contract still syncs its balance while preserving stored holdings and cost basis so the other
  accounts keep syncing.
