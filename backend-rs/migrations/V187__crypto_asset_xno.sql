-- Nano (XNO): Yahoo Finance quotes XNO-USD with no usable price, so learnCryptoTickers never
-- learns it and an XNO holding (e.g. a Kraken balance, synced as XNO since #1283) stays unpriced.
-- CoinGecko id `nano` is the canonical, ranked coin for the symbol; no equity trades as XNO.
-- SQLite counterpart: CURATED_CRYPTO_ASSETS in backend-rs/src/db/sqlite/seed.rs.
INSERT INTO crypto_asset (ticker, coingecko_id, name, source) VALUES
    ('XNO', 'nano', 'Nano', 'CURATED')
ON CONFLICT (ticker) DO NOTHING;
