-- A small SQLite schema: the SQLite counterpart of the PostgreSQL "shop"
-- fixture (no schemas, enums or sequences; SQLite has none).
CREATE TABLE customer (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    email VARCHAR(255) NOT NULL,
    name TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT customer_email_key UNIQUE (email)
);

CREATE TABLE "Order" (
    id INTEGER PRIMARY KEY,
    customer_id INTEGER NOT NULL REFERENCES customer (id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'new',
    total NUMERIC(12,2) NOT NULL DEFAULT 0,
    paid BOOLEAN DEFAULT 0,
    meta BLOB,
    CONSTRAINT order_total_positive CHECK (total >= 0)
);

CREATE INDEX order_customer_idx ON "Order" (customer_id);
CREATE UNIQUE INDEX order_status_total_uq ON "Order" (status, total);

CREATE TABLE invoice (
    id INTEGER PRIMARY KEY,
    order_id INTEGER NOT NULL,
    issued DATE NOT NULL,
    FOREIGN KEY (order_id) REFERENCES "Order" (id)
);

CREATE TABLE vat (
    country CHAR(2) NOT NULL,
    code VARCHAR(8) NOT NULL,
    rate REAL NOT NULL DEFAULT 0.25,
    PRIMARY KEY (country, code)
);

CREATE VIEW open_orders AS
    SELECT o.id, c.email FROM "Order" o JOIN customer c ON c.id = o.customer_id WHERE o.status <> 'shipped';
