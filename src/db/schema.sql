-- Heimdall 2.8.5 final schema and seed rows, as a fresh Heimdall install writes them
-- (php artisan migrate --seed). Only run on a database without a settings table.
CREATE TABLE "migrations" ("id" integer primary key autoincrement not null, "migration" varchar not null, "batch" integer not null);
CREATE TABLE "items" ("id" integer primary key autoincrement not null, "title" varchar not null, "colour" varchar, "icon" varchar, "url" varchar not null, "description" text, "pinned" tinyint(1) not null default '0', "order" integer not null default '0', "deleted_at" datetime, "created_at" datetime, "updated_at" datetime, "type" integer not null default '0', "user_id" integer not null default '1', "class" varchar, "appid" varchar, "appdescription" text, "role" text);
CREATE TABLE "settings" ("id" integer primary key autoincrement not null, "group_id" integer not null default '0', "key" varchar not null, "type" varchar not null default 'text', "options" text, "label" varchar not null, "value" varchar, "order" varchar not null default '0', "system" tinyint(1) not null default '0');
CREATE TABLE "setting_groups" ("id" integer primary key autoincrement not null, "title" varchar not null, "order" integer not null default '0');
CREATE INDEX "items_type_index" on "items" ("type");
CREATE TABLE "item_tag" ("item_id" integer not null, "tag_id" integer not null, "created_at" datetime, "updated_at" datetime, foreign key("item_id") references "items"("id") on delete cascade, foreign key("tag_id") references "items"("id") on delete cascade);
CREATE INDEX "item_tag_item_id_index" on "item_tag" ("item_id");
CREATE INDEX "item_tag_tag_id_index" on "item_tag" ("tag_id");
CREATE TABLE "users" ("id" integer primary key autoincrement not null, "username" varchar not null, "email" varchar not null, "avatar" varchar, "password" varchar, "autologin" varchar, "public_front" tinyint(1) not null default '0', "remember_token" varchar, "created_at" datetime, "updated_at" datetime);
CREATE UNIQUE INDEX "users_username_unique" on "users" ("username");
CREATE INDEX "users_autologin_index" on "users" ("autologin");
CREATE TABLE "password_reset_tokens" ("email" varchar not null, "token" varchar not null, "created_at" datetime);
CREATE INDEX "password_resets_email_index" on "password_reset_tokens" ("email");
CREATE INDEX "items_user_id_index" on "items" ("user_id");
CREATE TABLE "setting_user" ("setting_id" integer not null, "user_id" integer not null, "uservalue" varchar, foreign key("setting_id") references "settings"("id") on delete cascade, foreign key("user_id") references "users"("id") on delete cascade, primary key ("setting_id", "user_id"));
CREATE INDEX "setting_user_setting_id_index" on "setting_user" ("setting_id");
CREATE INDEX "setting_user_user_id_index" on "setting_user" ("user_id");
CREATE TABLE "applications" ("appid" varchar not null, "name" varchar not null, "sha" varchar, "icon" varchar, "website" varchar, "license" varchar, "description" text, "enhanced" tinyint(1) not null default '0', "tile_background" varchar not null default 'dark', "created_at" datetime, "updated_at" datetime, "class" varchar);
CREATE UNIQUE INDEX "applications_appid_unique" on "applications" ("appid");
CREATE UNIQUE INDEX "applications_name_unique" on "applications" ("name");
CREATE UNIQUE INDEX "applications_sha_unique" on "applications" ("sha");
CREATE TABLE "jobs" ("id" integer primary key autoincrement not null, "queue" varchar not null, "payload" text not null, "attempts" integer not null, "reserved_at" integer, "available_at" integer not null, "created_at" integer not null);
CREATE INDEX "jobs_queue_index" on "jobs" ("queue");
CREATE TABLE "failed_jobs" ("id" integer primary key autoincrement not null, "connection" text not null, "queue" text not null, "payload" text not null, "exception" text not null, "failed_at" datetime not null default CURRENT_TIMESTAMP);
CREATE INDEX "applications_class_index" on "applications" ("class");
CREATE TABLE "cache" ("key" varchar not null, "value" text not null, "expiration" integer not null, primary key ("key"));
CREATE TABLE "cache_locks" ("key" varchar not null, "owner" varchar not null, "expiration" integer not null, primary key ("key"));

-- One batch, so switching back to Heimdall does not re-run any migration.
INSERT INTO "migrations" ("id", "migration", "batch") VALUES
 (1, '2018_01_27_155922_create_items_table', 1),
 (2, '2018_02_04_185524_create_settings_table', 1),
 (3, '2018_02_04_185802_create_setting_groups_table', 1),
 (4, '2018_02_16_175830_add_columns_to_items_for_groups', 1),
 (5, '2018_02_16_193703_item_tag', 1),
 (6, '2018_10_12_122907_create_users_table', 1),
 (7, '2018_10_12_123036_create_password_resets_table', 1),
 (8, '2018_10_12_131222_add_user_id_to_items_table', 1),
 (9, '2018_10_12_140451_create_setting_user_pivot_table', 1),
 (10, '2018_10_18_110905_create_applications_table', 1),
 (11, '2018_10_23_132008_add_class_to_items_table', 1),
 (12, '2018_10_31_191604_create_jobs_table', 1),
 (13, '2018_11_06_112434_create_failed_jobs_table', 1),
 (14, '2022_03_15_140911_add_appid_to_items', 1),
 (15, '2022_03_16_093044_add_class_to_application', 1),
 (16, '2022_03_16_181343_add_app_description_to_items', 1),
 (17, '2023_01_27_121000_add_role_to_item', 1),
 (18, '2024_02_16_000000_rename_password_resets_table', 1),
 (19, '2025_07_17_134226_create_cache_table', 1),
 (20, '2026_07_09_120000_reassign_orphaned_items', 1);

INSERT INTO "setting_groups" ("id", "title", "order") VALUES
 (1, 'app.settings.system', 0),
 (2, 'app.settings.appearance', 1),
 (3, 'app.settings.miscellaneous', 2),
 (4, 'app.settings.advanced', 3);

INSERT INTO "settings" ("id", "group_id", "key", "type", "options", "label", "value", "order", "system") VALUES
 (1, 1, 'version', 'text', NULL, 'app.settings.version', '2.8.5', '0', 1),
 (2, 2, 'background_image', 'image', NULL, 'app.settings.background_image', NULL, '0', 0),
 (3, 3, 'homepage_search', 'boolean', NULL, 'app.settings.homepage_search', NULL, '0', 0),
 (4, 3, 'search_provider', 'select', '{"none":"app.options.none","google":"app.options.google","ddg":"app.options.ddg","qwant":"app.options.qwant","bing":"app.options.bing","startpage":"app.options.startpage"}', 'app.settings.search_provider', NULL, '0', 0),
 (5, 1, 'language', 'select', '{"az":"Azerbaijani (Azerbaijani)","br":"Breton (Breton)","cs":"Czech (Czech)","da":"Danish (Danish)","de":"German (German)","el":"Greek (Greek)","en":"English (English)","es":"Spanish (Spanish)","fi":"Finnish (Finnish)","fr":"French (French)","hu":"Hungarian (Hungarian)","it":"Italian (Italian)","jp":"Jp (Jp)","ko":"Korean (Korean)","lmo":"Lombard (Lombard)","nl":"Dutch (Dutch)","no":"Norwegian (Norwegian)","pl":"Polish (Polish)","pt":"Portuguese (Portuguese)","rs":"Rs (Rs)","ru":"Russian (Russian)","sl":"Slovenian (Slovenian)","sv":"Swedish (Swedish)","tr":"Turkish (Turkish)","uk":"Ukrainian (Ukrainian)","zh":"Chinese (Chinese)","zh_TW":"Zh (Chinese)"}', 'app.settings.language', 'en', '0', 0),
 (7, 3, 'window_target', 'select', '{"current":"app.settings.window_target.current","heimdall":"app.settings.window_target.one","_blank":"app.settings.window_target.new"}', 'app.settings.window_target', 'heimdall', '0', 0),
 (8, 1, 'support', 'text', NULL, 'app.settings.support', '<a rel="noopener" target="_blank" href="https://discord.gg/CCjHKn4">Discord</a> | <a rel="noopener" target="_blank" href="https://github.com/linuxserver/Heimdall">Github</a> | <a rel="noopener" target="_blank" href="https://blog.heimdall.site/">Blog</a>', '0', 1),
 (9, 1, 'donate', 'text', NULL, 'app.settings.donate', '<a rel="noopener" target="_blank" href="https://www.paypal.me/heimdall">Paypal</a>', '0', 1),
 (10, 4, 'custom_css', 'textarea', NULL, 'app.settings.custom_css', '', '0', 0),
 (11, 4, 'custom_js', 'textarea', NULL, 'app.settings.custom_js', '', '0', 0),
 (12, 2, 'trianglify', 'boolean', NULL, 'app.settings.trianglify', NULL, '0', 0),
 (13, 2, 'trianglify_seed', 'text', NULL, 'app.settings.trianglify_seed', 'heimdall', '0', 0),
 (14, 2, 'treat_tags_as', 'select', '{"folders":"app.settings.folders","tags":"app.settings.tags","categories":"app.settings.categories"}', 'app.settings.treat_tags_as', 'folders', '0', 0),
 (15, 4, 'default_tag', 'select', NULL, 'app.settings.default_tag', '', '0', 0),
 (16, 4, 'skip_tls_verification', 'boolean', NULL, 'app.settings.skip_tls_verification', '0', '0', 0);

-- The home dashboard tag must have id 0; every untagged item hangs off it.
INSERT INTO "items" ("id", "title", "colour", "icon", "url", "description", "pinned", "order", "created_at", "updated_at", "type", "user_id")
 VALUES (0, 'app.dashboard', NULL, NULL, '', NULL, 0, 0, datetime('now'), datetime('now'), 1, 0);

INSERT INTO "users" ("id", "username", "email", "avatar", "password", "autologin", "public_front", "created_at", "updated_at")
 VALUES (1, 'admin', 'admin@test.com', NULL, NULL, NULL, 0, datetime('now'), datetime('now'));
