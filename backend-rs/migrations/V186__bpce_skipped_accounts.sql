-- Allow BPCE sessions (Caisse d'Epargne, Banque Populaire) to persist partial-import warnings
-- (unavailable accounts and provisional balance-only fallbacks) in sidecar_session.skipped_accounts,
-- matching BoursoBank (V159). SQLite counterpart: V33__bpce_skipped_accounts.sql.

ALTER TABLE sidecar_session DROP CONSTRAINT ck_sidecar_session_skipped_accounts;
ALTER TABLE sidecar_session ADD CONSTRAINT ck_sidecar_session_skipped_accounts
    CHECK (skipped_accounts IS NULL OR bank IN ('BANQUE_POPULAIRE', 'BOURSO', 'CAISSE_EPARGNE'));
