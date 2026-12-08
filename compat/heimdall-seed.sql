-- Rows a fresh lscr.io/linuxserver/heimdall:v2.8.5-ls376 install seeds into /config/www/app.sqlite.
-- Captured by scripts/compat-record.sh; created_at/updated_at are from the capture run.

-- migrations
INSERT INTO migrations VALUES(1,'2018_01_27_155922_create_items_table',1);
INSERT INTO migrations VALUES(2,'2018_02_04_185524_create_settings_table',1);
INSERT INTO migrations VALUES(3,'2018_02_04_185802_create_setting_groups_table',1);
INSERT INTO migrations VALUES(4,'2018_02_16_175830_add_columns_to_items_for_groups',1);
INSERT INTO migrations VALUES(5,'2018_02_16_193703_item_tag',1);
INSERT INTO migrations VALUES(6,'2018_10_12_122907_create_users_table',1);
INSERT INTO migrations VALUES(7,'2018_10_12_123036_create_password_resets_table',1);
INSERT INTO migrations VALUES(8,'2018_10_12_131222_add_user_id_to_items_table',1);
INSERT INTO migrations VALUES(9,'2018_10_12_140451_create_setting_user_pivot_table',1);
INSERT INTO migrations VALUES(10,'2018_10_18_110905_create_applications_table',1);
INSERT INTO migrations VALUES(11,'2018_10_23_132008_add_class_to_items_table',1);
INSERT INTO migrations VALUES(12,'2018_10_31_191604_create_jobs_table',1);
INSERT INTO migrations VALUES(13,'2018_11_06_112434_create_failed_jobs_table',1);
INSERT INTO migrations VALUES(14,'2022_03_15_140911_add_appid_to_items',1);
INSERT INTO migrations VALUES(15,'2022_03_16_093044_add_class_to_application',1);
INSERT INTO migrations VALUES(16,'2022_03_16_181343_add_app_description_to_items',1);
INSERT INTO migrations VALUES(17,'2023_01_27_121000_add_role_to_item',1);
INSERT INTO migrations VALUES(18,'2024_02_16_000000_rename_password_resets_table',1);
INSERT INTO migrations VALUES(19,'2025_07_17_134226_create_cache_table',1);
INSERT INTO migrations VALUES(20,'2026_07_09_120000_reassign_orphaned_items',1);

-- setting_groups
INSERT INTO setting_groups VALUES(1,'app.settings.system',0);
INSERT INTO setting_groups VALUES(2,'app.settings.appearance',1);
INSERT INTO setting_groups VALUES(3,'app.settings.miscellaneous',2);
INSERT INTO setting_groups VALUES(4,'app.settings.advanced',3);

-- settings
INSERT INTO settings VALUES(1,1,'version','text',NULL,'app.settings.version','2.8.5','0',1);
INSERT INTO settings VALUES(2,2,'background_image','image',NULL,'app.settings.background_image',NULL,'0',0);
INSERT INTO settings VALUES(3,3,'homepage_search','boolean',NULL,'app.settings.homepage_search',NULL,'0',0);
INSERT INTO settings VALUES(4,3,'search_provider','select','{"none":"app.options.none","google":"app.options.google","ddg":"app.options.ddg","qwant":"app.options.qwant","bing":"app.options.bing","startpage":"app.options.startpage"}','app.settings.search_provider',NULL,'0',0);
INSERT INTO settings VALUES(5,1,'language','select','{"az":"Azerbaijani (Azerbaijani)","br":"Breton (Breton)","cs":"Czech (Czech)","da":"Danish (Danish)","de":"German (German)","el":"Greek (Greek)","en":"English (English)","es":"Spanish (Spanish)","fi":"Finnish (Finnish)","fr":"French (French)","hu":"Hungarian (Hungarian)","it":"Italian (Italian)","jp":"Jp (Jp)","ko":"Korean (Korean)","lmo":"Lombard (Lombard)","nl":"Dutch (Dutch)","no":"Norwegian (Norwegian)","pl":"Polish (Polish)","pt":"Portuguese (Portuguese)","rs":"Rs (Rs)","ru":"Russian (Russian)","sl":"Slovenian (Slovenian)","sv":"Swedish (Swedish)","tr":"Turkish (Turkish)","uk":"Ukrainian (Ukrainian)","zh":"Chinese (Chinese)","zh_TW":"Zh (Chinese)"}','app.settings.language','en','0',0);
INSERT INTO settings VALUES(7,3,'window_target','select','{"current":"app.settings.window_target.current","heimdall":"app.settings.window_target.one","_blank":"app.settings.window_target.new"}','app.settings.window_target','heimdall','0',0);
INSERT INTO settings VALUES(8,1,'support','text',NULL,'app.settings.support','<a rel="noopener" target="_blank" href="https://discord.gg/CCjHKn4">Discord</a> | <a rel="noopener" target="_blank" href="https://github.com/linuxserver/Heimdall">Github</a> | <a rel="noopener" target="_blank" href="https://blog.heimdall.site/">Blog</a>','0',1);
INSERT INTO settings VALUES(9,1,'donate','text',NULL,'app.settings.donate','<a rel="noopener" target="_blank" href="https://www.paypal.me/heimdall">Paypal</a>','0',1);
INSERT INTO settings VALUES(10,4,'custom_css','textarea',NULL,'app.settings.custom_css','','0',0);
INSERT INTO settings VALUES(11,4,'custom_js','textarea',NULL,'app.settings.custom_js','','0',0);
INSERT INTO settings VALUES(12,2,'trianglify','boolean',NULL,'app.settings.trianglify',NULL,'0',0);
INSERT INTO settings VALUES(13,2,'trianglify_seed','text',NULL,'app.settings.trianglify_seed','heimdall','0',0);
INSERT INTO settings VALUES(14,2,'treat_tags_as','select','{"folders":"app.settings.folders","tags":"app.settings.tags","categories":"app.settings.categories"}','app.settings.treat_tags_as','folders','0',0);
INSERT INTO settings VALUES(15,4,'default_tag','select',NULL,'app.settings.default_tag','','0',0);
INSERT INTO settings VALUES(16,4,'skip_tls_verification','boolean',NULL,'app.settings.skip_tls_verification','0','0',0);

-- items
INSERT INTO items VALUES(0,'app.dashboard',NULL,NULL,'',NULL,0,0,NULL,'2026-12-08 12:41:28','2026-12-08 12:41:28',1,0,NULL,NULL,NULL,NULL);

-- users
INSERT INTO users VALUES(1,'admin','admin@test.com',NULL,NULL,NULL,0,NULL,'2026-12-08 12:41:28','2026-12-08 12:41:28');

-- sqlite_sequence
INSERT INTO sqlite_sequence VALUES('migrations',20);
INSERT INTO sqlite_sequence VALUES('setting_groups',4);
INSERT INTO sqlite_sequence VALUES('settings',16);
INSERT INTO sqlite_sequence VALUES('items',0);
INSERT INTO sqlite_sequence VALUES('users',1);
