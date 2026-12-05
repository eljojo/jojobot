CREATE TABLE `charter_change` (
  `bot` varchar(191) NOT NULL,
  `changed_by` varchar(191) NOT NULL,
  `changed_at` varchar(40) NOT NULL,
  PRIMARY KEY (`bot`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `charter_change_write` (
  `bot` varchar(191) NOT NULL,
  `ordinal` int NOT NULL,
  `changed_by` varchar(191) NOT NULL,
  `changed_by_session` varchar(64),
  `changed_at` varchar(40) NOT NULL,
  PRIMARY KEY (`bot`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `displaced_type_field` (
  `type_name` varchar(191) NOT NULL,
  `key_name` varchar(191) NOT NULL,
  `ordinal` int NOT NULL,
  `holds` varchar(32) NOT NULL,
  `folds` varchar(16) NOT NULL DEFAULT 'newest',
  `required` tinyint(1) NOT NULL DEFAULT '1',
  `one_of` text,
  `replaced_on` varchar(16) NOT NULL,
  PRIMARY KEY (`type_name`,`key_name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `entity` (
  `id` varchar(191) NOT NULL,
  `kind` varchar(32) NOT NULL,
  `name` text NOT NULL,
  `source` varchar(255) NOT NULL,
  `crm` varchar(255),
  `parent` varchar(191),
  `boot` varchar(16) NOT NULL,
  `prose` longtext NOT NULL,
  `badge` varchar(16),
  `merged_into` varchar(191),
  `archived_reason` text,
  `archived_at` varchar(40),
  PRIMARY KEY (`id`),
  KEY `by_kind` (`kind`),
  KEY `by_parent` (`parent`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `entity_alias` (
  `entity` varchar(191) NOT NULL,
  `ordinal` int NOT NULL,
  `alias` text NOT NULL,
  PRIMARY KEY (`entity`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `entity_former_handle` (
  `former_handle` varchar(191) NOT NULL,
  `badge` varchar(16) NOT NULL,
  `changed_at` varchar(16) NOT NULL,
  `ordinal` int NOT NULL DEFAULT '1',
  PRIMARY KEY (`former_handle`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `entity_write` (
  `entity` varchar(191) NOT NULL,
  `ordinal` bigint NOT NULL,
  `written_at` varchar(40) NOT NULL,
  `kind` varchar(32),
  `name` text,
  `source` varchar(255),
  `crm` varchar(255),
  `parent` varchar(191),
  `boot` varchar(16),
  `archived_reason` text,
  `archived_at` varchar(40),
  `merged_into` varchar(191),
  `aliases` text,
  `prose` longtext,
  `badge` varchar(16),
  `session` varchar(64),
  PRIMARY KEY (`entity`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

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

CREATE TABLE `fact` (
  `entity` varchar(191) NOT NULL,
  `id` varchar(64) NOT NULL,
  `content` longtext NOT NULL,
  `details` longtext,
  `provenance` varchar(16) NOT NULL,
  `standing` varchar(16),
  `status` varchar(16) NOT NULL,
  `recorded_at` varchar(16) NOT NULL,
  `edge_shape` varchar(32),
  `edge_object` varchar(191),
  `event_kind` text,
  `derived_from` varchar(191),
  `derived_from_id` varchar(64),
  `inserted_at` varchar(40),
  `stale_after` varchar(16),
  `happened_at` varchar(16),
  `happened_through` varchar(16),
  `receipt` longtext,
  `app_stamp` longtext,
  PRIMARY KEY (`entity`,`id`),
  KEY `by_edge` (`edge_object`),
  KEY `by_source` (`derived_from`,`derived_from_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `fact_event_metadata` (
  `fact_home` varchar(191) NOT NULL,
  `fact_id` varchar(64) NOT NULL,
  `key` varchar(191) NOT NULL,
  `value` longtext NOT NULL,
  PRIMARY KEY (`fact_home`,`fact_id`,`key`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `fact_event_ref` (
  `fact_home` varchar(191) NOT NULL,
  `fact_id` varchar(64) NOT NULL,
  `ordinal` int NOT NULL,
  `entity` varchar(191) NOT NULL,
  PRIMARY KEY (`fact_home`,`fact_id`,`ordinal`),
  KEY `by_entity` (`entity`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `fact_stands_for` (
  `fact_home` varchar(191) NOT NULL,
  `fact_id` varchar(64) NOT NULL,
  `ordinal` int NOT NULL,
  `source_home` varchar(191) NOT NULL,
  `source_id` varchar(64) NOT NULL,
  PRIMARY KEY (`fact_home`,`fact_id`,`ordinal`),
  KEY `by_source` (`source_home`,`source_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `fact_write` (
  `entity` varchar(191) NOT NULL,
  `fact_id` varchar(64) NOT NULL,
  `ordinal` bigint NOT NULL,
  `content` longtext NOT NULL,
  `details` longtext,
  `provenance` varchar(16) NOT NULL,
  `standing` varchar(16),
  `status` varchar(16) NOT NULL,
  `recorded_at` varchar(16) NOT NULL,
  `edge_shape` varchar(32),
  `edge_object` varchar(191),
  `derived_from` varchar(191),
  `derived_from_id` varchar(64),
  `inserted_at` varchar(40),
  `stale_after` varchar(16),
  `written_at` varchar(40),
  `happened_at` varchar(16),
  `happened_through` varchar(16),
  `session` varchar(64),
  `refs` longtext,
  `stands_for` longtext,
  `receipt` longtext,
  `app_stamp` longtext,
  `bot` varchar(191),
  PRIMARY KEY (`entity`,`fact_id`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `field_link` (
  `entity` varchar(191) NOT NULL,
  `key` varchar(191) NOT NULL,
  `ordinal` bigint NOT NULL,
  `target` varchar(191) NOT NULL,
  PRIMARY KEY (`entity`,`key`,`ordinal`,`target`),
  KEY `by_target` (`target`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `field_write` (
  `entity` varchar(191) NOT NULL,
  `key` varchar(191) NOT NULL,
  `ordinal` bigint NOT NULL,
  `value` longtext,
  `fact_id` varchar(64) NOT NULL,
  `write_class` varchar(8) NOT NULL DEFAULT 'legacy',
  `written_at` varchar(40),
  `fact_write_ordinal` bigint,
  `live_clear` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`entity`,`key`,`ordinal`),
  KEY `by_record` (`entity`,`fact_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `handover` (
  `what` varchar(64) NOT NULL,
  `state` varchar(16) NOT NULL,
  PRIMARY KEY (`what`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `journal_entry` (
  `session` varchar(64) NOT NULL,
  `id` varchar(64) NOT NULL,
  `ordinal` int NOT NULL,
  `at` varchar(48) NOT NULL,
  `text` longtext NOT NULL,
  `touched` varchar(48),
  `beat` varchar(191),
  `happened_on` varchar(10),
  `closing_focus` text,
  `closing` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`session`,`id`),
  KEY `in_order` (`session`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `journal_entry_write` (
  `session` varchar(64) NOT NULL,
  `entry` varchar(64) NOT NULL,
  `ordinal` int NOT NULL,
  `text` longtext NOT NULL,
  `touched` varchar(48),
  `written_at` varchar(40) NOT NULL,
  PRIMARY KEY (`session`,`entry`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `kind` (
  `token` varchar(64) NOT NULL,
  `origin` varchar(16) NOT NULL DEFAULT 'declared',
  PRIMARY KEY (`token`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `ledger_rows_unparsed` (
  `source_table` varchar(32) NOT NULL,
  `key_digest` char(64) NOT NULL,
  `source_key` longtext NOT NULL,
  `row_json` longtext NOT NULL,
  PRIMARY KEY (`source_table`,`key_digest`)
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

CREATE TABLE `mailbox` (
  `name` varchar(191) NOT NULL,
  `owner` varchar(191) NOT NULL,
  PRIMARY KEY (`name`),
  KEY `by_owner` (`owner`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `merge_event` (
  `merge_no` bigint NOT NULL,
  `ordinal` bigint NOT NULL,
  `folded` varchar(191) NOT NULL,
  `survivor` varchar(191) NOT NULL,
  `merged_at` varchar(40) NOT NULL,
  `session` varchar(64),
  `folded_id` varchar(64),
  `survivor_id` varchar(64),
  PRIMARY KEY (`merge_no`,`ordinal`),
  KEY `merge_event_by_folded` (`folded`,`folded_id`),
  KEY `merge_event_by_survivor` (`survivor`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `message` (
  `id` varchar(64) NOT NULL,
  `mailbox` varchar(191) NOT NULL,
  `ordinal` bigint NOT NULL,
  `body` longtext NOT NULL,
  `subject` text,
  `sender` varchar(191) NOT NULL,
  `sent_at` varchar(48) NOT NULL,
  `state` varchar(16) NOT NULL,
  `notes` text,
  `in_reply_to` varchar(64),
  `sender_mail_waiting_at_send` bigint,
  `posted_by_session` varchar(64),
  `quarantined_by` varchar(191),
  `quarantined_at` varchar(48),
  `quarantine_reason` text,
  `supersedes` varchar(64),
  PRIMARY KEY (`id`),
  KEY `by_sender` (`sender`),
  KEY `by_supersedes` (`supersedes`),
  KEY `in_order` (`mailbox`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `message_delivery` (
  `message_id` varchar(64) NOT NULL,
  `taken_by` varchar(16) NOT NULL,
  PRIMARY KEY (`message_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `message_event` (
  `message_id` varchar(64) NOT NULL,
  `ordinal` int NOT NULL,
  `kind` varchar(16) NOT NULL,
  `at` varchar(40) NOT NULL,
  `by_session` varchar(64),
  `by_box` varchar(191),
  `prior_state` varchar(16) NOT NULL,
  `notes` text,
  `reason` text,
  PRIMARY KEY (`message_id`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `push_attempt` (
  `message_id` varchar(64) NOT NULL,
  `ordinal` int NOT NULL,
  `attempted_at` varchar(40) NOT NULL,
  `outcome` varchar(16) NOT NULL,
  `next_attempt_at` varchar(40),
  PRIMARY KEY (`message_id`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `push_outbox` (
  `message_id` varchar(64) NOT NULL,
  `state` varchar(12) NOT NULL,
  `enqueued_at` varchar(48) NOT NULL,
  `attempts` int NOT NULL,
  `next_attempt_at` varchar(48) NOT NULL,
  `finished_at` varchar(48),
  PRIMARY KEY (`message_id`),
  KEY `by_state` (`state`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `role_lease_heartbeat` (
  `role` varchar(191) NOT NULL,
  `moment` varchar(64) NOT NULL,
  `written_at` varchar(64) NOT NULL,
  PRIMARY KEY (`role`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `run_call_count` (
  `run` varchar(64) NOT NULL,
  `verb` varchar(48) NOT NULL,
  `outcome` varchar(8) NOT NULL,
  `fix_by` varchar(8) NOT NULL,
  `calls` bigint NOT NULL,
  `code` varchar(48) NOT NULL DEFAULT '',
  PRIMARY KEY (`run`,`verb`,`outcome`,`fix_by`,`code`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `served_day` (
  `session` varchar(64) NOT NULL,
  `day` varchar(10) NOT NULL,
  `chars` bigint NOT NULL,
  PRIMARY KEY (`session`,`day`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `session` (
  `id` varchar(64) NOT NULL,
  `sid` varchar(64),
  `bot` varchar(191) NOT NULL,
  `focus` text NOT NULL,
  `started_at` varchar(48) NOT NULL,
  `state` varchar(16) NOT NULL,
  `timezone` varchar(64),
  `started_on` varchar(10),
  `served_chars` bigint NOT NULL DEFAULT '0',
  `stated_day` varchar(10),
  `wrap_window` varchar(80),
  `charter_told_at` varchar(40),
  `key_hash` varchar(64),
  `retired_key_hash` varchar(64),
  `retired_at` varchar(40),
  `retired_by` varchar(16),
  `taken_at` varchar(40),
  `displaced_by` varchar(16),
  `agent` varchar(191),
  PRIMARY KEY (`id`),
  KEY `by_agent` (`agent`),
  KEY `by_bot` (`bot`),
  KEY `by_key_hash` (`key_hash`),
  KEY `by_retired_key_hash` (`retired_key_hash`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `session_key` (
  `name` varchar(64) NOT NULL,
  `key_hash` varchar(64) NOT NULL,
  `bot` varchar(191) NOT NULL,
  `zone` varchar(64),
  `day` varchar(10),
  `minted_at` varchar(48) NOT NULL,
  PRIMARY KEY (`name`),
  KEY `by_key_hash` (`key_hash`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `session_teaching` (
  `sid` varchar(64) NOT NULL,
  `domain` varchar(64) NOT NULL,
  `taught_at` varchar(48) NOT NULL,
  PRIMARY KEY (`sid`,`domain`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `session_write` (
  `session` varchar(64) NOT NULL,
  `ordinal` bigint NOT NULL,
  `written_at` varchar(40),
  `changed` varchar(32),
  `value` text,
  PRIMARY KEY (`session`,`ordinal`),
  KEY `by_agent` (`changed`,`value`(191),`session`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `store_pass` (
  `name` varchar(64) NOT NULL,
  `finished_at` varchar(40) NOT NULL,
  PRIMARY KEY (`name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `supplied_handle` (
  `handle` varchar(191) NOT NULL,
  PRIMARY KEY (`handle`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `tool_call_count` (
  `bot_key` varchar(191) NOT NULL,
  `day` varchar(10) NOT NULL,
  `verb` varchar(48) NOT NULL,
  `outcome` varchar(8) NOT NULL,
  `fix_by` varchar(8) NOT NULL,
  `calls` bigint NOT NULL,
  `code` varchar(48) NOT NULL DEFAULT '',
  PRIMARY KEY (`bot_key`,`day`,`verb`,`outcome`,`fix_by`,`code`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `type_field` (
  `type_name` varchar(191) NOT NULL,
  `key_name` varchar(191) NOT NULL,
  `ordinal` int NOT NULL,
  `holds` varchar(32) NOT NULL,
  `origin` varchar(16) NOT NULL DEFAULT 'declared',
  `folds` varchar(16) NOT NULL DEFAULT 'newest',
  `owner` varchar(16) NOT NULL DEFAULT 'type',
  `required` tinyint(1) NOT NULL DEFAULT '1',
  `one_of` text,
  `must` text,
  PRIMARY KEY (`type_name`,`key_name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

CREATE TABLE `type_write` (
  `name` varchar(191) NOT NULL,
  `ordinal` int NOT NULL,
  `written_at` varchar(40) NOT NULL,
  `by_session` varchar(64),
  `fields` longtext NOT NULL,
  PRIMARY KEY (`name`,`ordinal`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_bin;

