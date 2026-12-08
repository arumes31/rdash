-- Synthetic fixture content applied on top of a fresh Heimdall database (no real data).
-- Tags are items with type 1; item_tag links an app (type 0) to a tag (0 = the seeded dashboard tag).
INSERT INTO items (id, title, colour, icon, url, description, pinned, "order", deleted_at, created_at, updated_at, type, user_id, class, appid, appdescription, role) VALUES
  (1, 'Media', '#3a6ea5', NULL, 'media', NULL, 1, 0, NULL, '2026-01-01 00:00:00', '2026-01-01 00:00:00', 1, 1, NULL, NULL, NULL, NULL),
  (2, 'Network', '#7a3aa5', NULL, 'network', NULL, 0, 1, NULL, '2026-01-01 00:00:00', '2026-01-01 00:00:00', 1, 1, NULL, NULL, NULL, NULL),
  (3, 'Example Stats', '#e5a00d', NULL, 'http://tautulli.invalid:8181', NULL, 1, 0, NULL, '2026-01-01 00:00:00', '2026-01-01 00:00:00', 0, 1, NULL, NULL, 'Synthetic Tautulli tile', NULL),
  (4, 'Example Router', '#161b1f', NULL, 'https://router.invalid', NULL, 1, 1, NULL, '2026-01-01 00:00:00', '2026-01-01 00:00:00', 0, 1, NULL, NULL, NULL, NULL),
  (5, 'Example Wiki', '#ffffff', NULL, 'https://wiki.invalid/start', 'plain description', 0, 2, NULL, '2026-01-01 00:00:00', '2026-01-01 00:00:00', 0, 1, NULL, NULL, NULL, NULL),
  (6, 'Deleted Tile', '#000000', NULL, 'https://deleted.invalid', NULL, 0, 3, '2026-01-02 00:00:00', '2026-01-01 00:00:00', '2026-01-02 00:00:00', 0, 1, NULL, NULL, NULL, NULL);

INSERT INTO item_tag (item_id, tag_id, created_at, updated_at) VALUES
  (1, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
  (2, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
  (3, 1, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
  (4, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
  (4, 2, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
  (5, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
  (6, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00');
