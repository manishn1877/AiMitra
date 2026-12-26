# AiMitra on the web

A chat-only web version of AiMitra. The desktop app does not depend on it.

- **Cloudflare Worker** (`worker/`): serves the site, checks sign-in, counts messages and calls Workers AI.
- **Supabase** (`supabase/`): sign-in and saved chats. Row Level Security keeps each user's chats private.
- **Skills:** the starter skills in [`../skills`](../skills/README.md), used by typing `/name`.
- **Sidebar:** Chat, Workspace (points to the desktop app), Library (your standing instructions), Tools (compare two models) and Settings.
- **Auto mode:** code questions and ordinary chat go to different models first. If one fails to start, the other answers. Each reply shows the model's name.

## Set up

1. Create a Supabase project and apply the files in `supabase/migrations/` in order.
2. Put the project URL and **publishable** key in `wrangler.jsonc`. Never put a secret or service-role key there.
3. Deploy: add a Cloudflare API token (template **Edit Cloudflare Workers**) as the repository secret
   `CLOUDFLARE_API_TOKEN`, then run the **Deploy web** workflow. From your own computer, `npm ci && npm run deploy` also works.
4. In Supabase, set the Site URL to the deployed address.

## Google and GitHub sign-in

The buttons appear on the sign-in screen once a provider is enabled in Supabase (**Authentication → Sign In / Providers**). Client secrets go only into Supabase, never into this repository.

Both providers need this callback address: `https://<project-ref>.supabase.co/auth/v1/callback`

- **Google:** in Google Cloud Console, create an OAuth client of type *Web application*. Add the site's address as an authorized JavaScript origin and the callback as a redirect URI. Publish the app so people other than test users can sign in.
- **GitHub:** under *Settings → Developer settings → OAuth Apps*, create an app with the site as its homepage and the callback address above.

## Check

`npm test` and `npm run build`. For the privacy rules, run `supabase/rls_test.sql` from `supabase/` against an empty, throwaway Postgres.

## Limits (free plans, checked December 2026)

- Each account: `MESSAGE_LIMIT` messages in total (50). A comparison uses two.
- Workers AI: 10,000 neurons a day, shared by all users. Replies stop when it runs out, until 00:00 UTC.
- Supabase: 500 MB database; the project pauses after a week without use.
- Supabase's built-in email only reaches your own team members. Others need Google or GitHub sign-in, or your own SMTP server.
