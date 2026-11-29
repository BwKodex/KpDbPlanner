-- A MariaDB schema. sqlparser has no MariaDB dialect: it reads this with its
-- MySQL one. What imports, and the known gaps (each a KP1100 error that skips
-- only its own statement), are recorded in this fixture's stdout:
--
--   * `TRANSACTIONAL=1 PAGE_CHECKSUM=1` and `PAGE_COMPRESSED=1` table options
--   * `WITH SYSTEM VERSIONING`
--   * `PERIOD FOR` application-time periods
--   * `PERSISTENT` generated columns
--   * `NOCYCLE` / `NO CYCLE` ... in CREATE SEQUENCE
--
-- MariaDB types: UUID maps to the uuid Logical type; INET6 reads as an unknown type (KP1102).

CREATE SEQUENCE `invoice_seq` START WITH 1000 MINVALUE 1 MAXVALUE 99999 INCREMENT BY 1 CACHE 100 CYCLE;

CREATE TABLE `account` (
  `id` bigint(20) NOT NULL AUTO_INCREMENT,
  `public_id` uuid NOT NULL,
  `last_ip` inet6 DEFAULT NULL,
  `invoice_no` bigint(20) NOT NULL DEFAULT nextval(`invoice_seq`),
  `note` longtext CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL CHECK (json_valid(`note`)),
  PRIMARY KEY (`id`),
  UNIQUE KEY `uq_account_public` (`public_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;

CREATE TABLE `audit` (
  `id` int(11) NOT NULL,
  `what` varchar(100) DEFAULT NULL
) ENGINE=Aria TRANSACTIONAL=1 PAGE_CHECKSUM=1;

CREATE TABLE `price` (
  `id` int(11) NOT NULL,
  `amount` decimal(10,2) NOT NULL
) WITH SYSTEM VERSIONING;

CREATE TABLE `slot` (
  `id` int(11) NOT NULL,
  `starts` date NOT NULL,
  `ends` date NOT NULL,
  PERIOD FOR `booked` (`starts`, `ends`)
);

CREATE TABLE `product` (
  `id` int(11) NOT NULL,
  `price` int(11) NOT NULL,
  `double_price` int(11) AS (`price` * 2) PERSISTENT,
  PRIMARY KEY (`id`)
);

CREATE TABLE `plain` (
  `id` int(11) NOT NULL,
  PRIMARY KEY (`id`)
);
