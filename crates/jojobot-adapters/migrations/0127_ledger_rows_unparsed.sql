-- Where a ledger row the 9.3.3 import could not read is kept.
--
-- **The drops of `request_receipt`, `request_part` and `app_write` erase a row whose
-- `written_at` does not parse, because no release can import it into the log.** The drop
-- copies that row here first, whole, so it stays readable after its table is gone. The
-- table is empty on a store that holds no such row.
--
-- **One row for each source row.** `source_key` is the source table's primary key as a JSON
-- array, and `key_digest` is its SHA-256 as hex. The digest is the key of this table: the
-- escaped array of the widest source key is longer than a primary key may be, and the
-- digest has one width. A drop that runs again after a failure leaves one copy, not two.
-- `row_json` is every column of the source row, as JSON text.
CREATE TABLE ledger_rows_unparsed (
    source_table VARCHAR(32) NOT NULL,
    key_digest   CHAR(64)    NOT NULL,
    source_key   LONGTEXT    NOT NULL,
    row_json     LONGTEXT    NOT NULL,
    PRIMARY KEY (source_table, key_digest)
);
