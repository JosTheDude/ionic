CREATE TABLE accounts (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  -- Negative ids belong to the development sign-in and can never come from GitHub.
  github_id bigint NOT NULL UNIQUE,
  github_login text NOT NULL,
  -- Null until the person finishes /welcome. Always lowercase.
  handle text UNIQUE CHECK (handle = lower(handle)),
  public boolean NOT NULL DEFAULT false,
  age_confirmed_at timestamptz,
  tz text,
  last_sync_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE sessions (
  token_hash bytea PRIMARY KEY,
  account_id bigint NOT NULL REFERENCES accounts ON DELETE CASCADE,
  expires_at timestamptz NOT NULL
);
CREATE INDEX sessions_account ON sessions (account_id);
CREATE INDEX sessions_expiry ON sessions (expires_at);

CREATE TABLE devices (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  account_id bigint NOT NULL REFERENCES accounts ON DELETE CASCADE,
  uid uuid NOT NULL,
  name text NOT NULL,
  last_sync_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (account_id, uid),
  UNIQUE (account_id, id)
);

-- One row per signed-in CLI. device_id is filled by its first sync.
CREATE TABLE device_tokens (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  token_hash bytea NOT NULL UNIQUE,
  account_id bigint NOT NULL REFERENCES accounts ON DELETE CASCADE,
  device_id bigint UNIQUE REFERENCES devices ON DELETE CASCADE,
  name text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX device_tokens_account ON device_tokens (account_id);

-- Short-lived `ionic login` requests.
CREATE TABLE device_links (
  device_hash bytea PRIMARY KEY,
  user_code text NOT NULL UNIQUE,
  name text NOT NULL,
  account_id bigint REFERENCES accounts ON DELETE CASCADE,
  expires_at timestamptz NOT NULL
);
CREATE INDEX device_links_account ON device_links (account_id);
CREATE INDEX device_links_expiry ON device_links (expires_at);

CREATE TABLE projects (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  account_id bigint NOT NULL REFERENCES accounts ON DELETE CASCADE,
  -- SHA-256 of the CLI's project key, or '' for time without a project.
  key text NOT NULL,
  name text NOT NULL,
  published boolean NOT NULL DEFAULT false,
  UNIQUE (account_id, key),
  UNIQUE (account_id, id)
);

-- A mask has 360 bits, one per 10-second slice. An all-zero mask is stored empty.
-- The composite keys let cascades use the primary key's account_id prefix.
CREATE TABLE hours (
  account_id bigint NOT NULL,
  hour integer NOT NULL,
  device_id bigint NOT NULL,
  project_id bigint NOT NULL,
  rules smallint NOT NULL,
  you bytea NOT NULL CHECK (octet_length(you) IN (0, 45)),
  agent bytea NOT NULL CHECK (octet_length(agent) IN (0, 45)),
  PRIMARY KEY (account_id, hour, device_id, project_id),
  FOREIGN KEY (account_id, device_id) REFERENCES devices (account_id, id) ON DELETE CASCADE,
  FOREIGN KEY (account_id, project_id) REFERENCES projects (account_id, id) ON DELETE CASCADE
);

CREATE TABLE seals (
  account_id bigint NOT NULL,
  device_id bigint NOT NULL,
  seq bigint NOT NULL,
  root bytea NOT NULL CHECK (octet_length(root) = 32),
  count integer NOT NULL,
  -- What the CLI says, and when this server first saw it. Only the second is evidence.
  sealed_at timestamptz NOT NULL,
  received_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (account_id, device_id, seq),
  FOREIGN KEY (account_id, device_id) REFERENCES devices (account_id, id) ON DELETE CASCADE
);
