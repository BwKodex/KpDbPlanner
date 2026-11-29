-- A small MySQL schema, in the style of mysqldump --no-data.
/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */;
/*!40101 SET NAMES utf8mb4 */;

DROP TABLE IF EXISTS `customer`;
CREATE TABLE `customer` (
  `id` int unsigned NOT NULL AUTO_INCREMENT COMMENT 'Surrogate key',
  `email` varchar(255) COLLATE utf8mb4_bin NOT NULL,
  `status` enum('new','active','closed') NOT NULL DEFAULT 'new',
  `is_vip` tinyint(1) NOT NULL DEFAULT '0',
  `credit` decimal(12,2) NOT NULL DEFAULT '0.00',
  `profile` json DEFAULT NULL,
  `created_at` timestamp NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  PRIMARY KEY (`id`),
  UNIQUE KEY `uq_customer_email` (`email`),
  KEY `ix_customer_status` (`status`) USING BTREE,
  FULLTEXT KEY `ft_customer_email` (`email`)
) ENGINE=InnoDB AUTO_INCREMENT=12 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='People who buy things';

DROP TABLE IF EXISTS `order`;
CREATE TABLE `order` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `customer_id` int unsigned NOT NULL,
  `total` decimal(12,2) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `ix_order_customer` (`customer_id`),
  CONSTRAINT `fk_order_customer` FOREIGN KEY (`customer_id`) REFERENCES `customer` (`id`) ON DELETE CASCADE,
  CONSTRAINT `ck_order_total` CHECK ((`total` >= 0))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4
PARTITION BY HASH (`id`) PARTITIONS 4;

CREATE ALGORITHM=UNDEFINED DEFINER=`root`@`localhost` SQL SECURITY DEFINER VIEW `open_orders` AS select `order`.`id` AS `id`,`order`.`total` AS `total` from `order`;

DELIMITER ;;
CREATE TRIGGER `order_bi` BEFORE INSERT ON `order` FOR EACH ROW BEGIN
  SET NEW.total = ABS(NEW.total);
END ;;
DELIMITER ;

GRANT SELECT ON `shop`.* TO 'reporter'@'%';
