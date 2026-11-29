-- A small SQLite schema, in the style of `sqlite3 shop.db .dump`.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE IF NOT EXISTS "customer" (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  email TEXT NOT NULL UNIQUE,
  name VARCHAR(80),
  credit NUMERIC(12,2) NOT NULL DEFAULT 0,
  vip BOOLEAN NOT NULL DEFAULT 0,
  created DATETIME DEFAULT CURRENT_TIMESTAMP,
  big BIGINT,
  CHECK (credit >= 0)
);
INSERT INTO customer VALUES(1,'a@example.com','Ann',0,1,NULL,NULL);
CREATE TABLE sqlite_sequence(name,seq);
CREATE TABLE "order" (
  id INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customer(id) ON DELETE CASCADE,
  total NUMERIC NOT NULL
) STRICT;
CREATE UNIQUE INDEX ix_order_customer ON "order"(customer_id, total);
CREATE INDEX ix_big_customers ON customer(big) WHERE big > 100;
CREATE VIEW open_orders AS SELECT id, total FROM "order";
CREATE TRIGGER order_ai AFTER INSERT ON "order" BEGIN
  UPDATE customer SET credit = credit - new.total WHERE id = new.customer_id;
  UPDATE customer SET vip = 1 WHERE credit < 0;
END;
CREATE VIRTUAL TABLE note_search USING fts5(body);
COMMIT;
