CREATE TABLE `event_log` (
  `slot` varchar(66) NOT NULL,
  `first_position` bigint unsigned,
  `last_position` bigint unsigned NOT NULL,
  `payload` longblob NOT NULL,
  `checksum` char(64),
  PRIMARY KEY (`slot`),
  KEY `event_log_tail` (`last_position`),
  UNIQUE KEY `first_position` (`first_position`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `log_snapshot` (
  `slot` varchar(32) NOT NULL,
  `covered_position` bigint unsigned NOT NULL,
  `snapshot_format_version` int unsigned NOT NULL,
  `projection_version` int unsigned NOT NULL,
  `log_identity` varchar(191) NOT NULL,
  `representation_epoch` bigint unsigned NOT NULL,
  `erasure_epoch` bigint unsigned NOT NULL,
  `batch_checksum` binary(32) NOT NULL,
  `created_at` varchar(40) NOT NULL,
  `checksum` binary(32) NOT NULL,
  `serialized_length` bigint unsigned NOT NULL,
  `body` longblob NOT NULL,
  PRIMARY KEY (`slot`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `role_lease_heartbeat` (
  `role` varchar(191) NOT NULL,
  `moment` varchar(64) NOT NULL,
  `written_at` varchar(64) NOT NULL,
  PRIMARY KEY (`role`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;
