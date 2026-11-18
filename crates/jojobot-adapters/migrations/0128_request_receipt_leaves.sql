-- The `request_receipt` table, retired. The event log holds the ledger since the
-- build that imported it, and nothing reads or writes this table now. A
-- migration drops it so the ledger of migrations still tells what ran on a live
-- store.
DROP TABLE request_receipt;
