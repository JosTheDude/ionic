-- Accounts belong to a Navauth subject instead of a GitHub user.
ALTER TABLE accounts ADD COLUMN subject text;
ALTER TABLE accounts ADD COLUMN suggested_handle text;

-- Development accounts keep working. An account made with GitHub is kept, but nobody can sign in to it
-- until its subject is set by hand, because a matching name proves nothing.
UPDATE accounts SET subject = CASE WHEN github_id < 0 THEN 'dev:' || github_login ELSE 'github:' || github_id END;

DELETE FROM sessions USING accounts WHERE accounts.id = sessions.account_id AND accounts.github_id > 0;

ALTER TABLE accounts ALTER COLUMN subject SET NOT NULL;
ALTER TABLE accounts ADD CONSTRAINT accounts_subject_key UNIQUE (subject);
ALTER TABLE accounts DROP COLUMN github_id, DROP COLUMN github_login;

COMMENT ON COLUMN accounts.subject IS 'The "sub" Navauth gave this person. "dev:" marks development sign-ins and can never come from Navauth.';
COMMENT ON COLUMN accounts.suggested_handle IS 'Fills the handle box on /welcome. Cleared once a handle is chosen.';
