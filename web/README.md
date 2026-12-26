# AiMitra on the web

A chat-only web version of AiMitra. The desktop app does not depend on it.

- **Cloudflare Worker** (`worker/`): serves the site, checks sign-in, counts messages and calls Workers AI.
- **Supabase** (`supabase/`): sign-in and saved chats. Row Level Security keeps each user's chats private.
- **Sidebar:** Chat, Workspace (points to the desktop app), Library (your standing instructions), Tools (compare two models) and Settings.
- **Auto mode:** code questions and ordinary chat go to different models first. If one fails to start, the other answers. Each reply shows the model's name.

## Set up

1. Create a Supabase project and apply `supabase/migrations/0001_chat.sql`.
2. Put the project URL and **publishable** key in `wrangler.jsonc`. Never put a secret or service-role key there.
3. Deploy: add a Cloudflare API token (template **Edit Cloudflare Workers**) as the repository secret
   `CLOUDFLARE_API_TOKEN`, then run the **Deploy web** workflow. From your own computer, `npm ci && npm run deploy` also works.
4. In Supabase, set the Site URL to the deployed address.

## Check

`npm test` and `npm run build`. For the privacy rules, run `supabase/rls_test.sql` from `supabase/` against an empty, throwaway Postgres.

## Limits (free plans, checked December 2026)

- Workers AI: 10,000 neurons a day, shared by all users. Replies stop when it runs out, until 00:00 UTC.
- Each user: `DAILY_LIMIT` messages a day (50).
- Supabase: 500 MB database; the project pauses after a week without use.
- Supabase's built-in email only reaches your own team members. Others need your own SMTP server.
