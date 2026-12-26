-- Run against a throwaway Postgres only. Stands in for the parts Supabase provides.
\set ON_ERROR_STOP on
create role anon; create role authenticated;
create schema auth;
create table auth.users (id uuid primary key);
create function auth.uid() returns uuid language sql stable as $$ select nullif(current_setting('test.uid', true), '')::uuid $$;
grant usage on schema auth, public to anon, authenticated;
\i migrations/0001_chat.sql
\i migrations/0002_total_limit.sql
insert into auth.users values ('00000000-0000-0000-0000-00000000000a'), ('00000000-0000-0000-0000-00000000000b');

set role authenticated;
set test.uid = '00000000-0000-0000-0000-00000000000a';
insert into public.conversations (id, title) values ('11111111-1111-1111-1111-111111111111', 'private');
insert into public.messages (conversation_id, role, content) values ('11111111-1111-1111-1111-111111111111', 'user', 'secret');

set test.uid = '00000000-0000-0000-0000-00000000000b';
do $$
declare n integer;
begin
  assert (select count(*) from public.conversations) = 0, 'B can see A''s chats';
  assert (select count(*) from public.messages) = 0, 'B can see A''s messages';
  delete from public.conversations; get diagnostics n = row_count;
  assert n = 0, 'B deleted A''s chat';
  begin
    insert into public.messages (conversation_id, role, content) values ('11111111-1111-1111-1111-111111111111', 'user', 'intrude');
    raise exception 'B wrote into A''s chat';
  exception when foreign_key_violation then null; end;
  begin
    insert into public.conversations (user_id, title) values ('00000000-0000-0000-0000-00000000000a', 'forged');
    raise exception 'B created a chat as A';
  exception when insufficient_privilege then null; end;
  begin
    perform * from public.usage_daily;
    raise exception 'usage table is readable';
  exception when insufficient_privilege then null; end;
  assert (select count(model) from public.messages) = 0, 'B sees model names';
  assert public.count_message() = 1 and public.count_message() = 2, 'counter';
end $$;

reset role;
-- Messages from earlier days still count towards the limit.
insert into public.usage_daily values ('00000000-0000-0000-0000-00000000000a', '2000-01-01', 40);
set role authenticated; set test.uid = '00000000-0000-0000-0000-00000000000a';
do $$ begin assert public.count_message() = 41, 'total count'; end $$;
reset role; set role anon;
do $$ begin
  begin perform public.count_message(); raise exception 'anon can count'; exception when insufficient_privilege then null; end;
  begin perform * from public.messages; raise exception 'anon can read'; exception when insufficient_privilege then null; end;
end $$;
select 'RLS checks passed';
