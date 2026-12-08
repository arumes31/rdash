-- "locked" fixture: the admin has a password (synthetic: compat-password), so logged-out
-- visitors are sent to the login flow. Applied after items.sql.
UPDATE users SET password = '$2y$12$KlwaKdt9z0MLsYZ8wCLL0OD9TB0yC/UF/fICPJSbgABqVbcbR/tGC' WHERE id = 1;
