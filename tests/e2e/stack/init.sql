-- Required before recent HS images start their HTTP server. Preserve any
-- explicit policy already present in a retained local database volume.
INSERT INTO configs (key, config)
VALUES ('payment_callback', '{"mode":"migration"}')
ON CONFLICT (key) DO NOTHING;
