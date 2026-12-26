-- The limit is now on all messages an account has ever sent, not on one day's.
create or replace function public.count_message() returns integer
language plpgsql security definer set search_path = '' as $$
declare total integer;
begin
  if auth.uid() is null then raise exception 'not signed in' using errcode = '42501'; end if;
  insert into public.usage_daily as u (user_id, day, messages)
  values (auth.uid(), (now() at time zone 'utc')::date, 1)
  on conflict (user_id, day) do update set messages = u.messages + 1;
  select sum(messages) into total from public.usage_daily where user_id = auth.uid();
  return total;
end $$;
