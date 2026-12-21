-- Team runs are independent tasks: detach team runs that were previously merged
-- into the conversation thread that started them.
UPDATE runs SET thread_id = id
WHERE thread_id IS NOT NULL
  AND thread_id != id
  AND EXISTS (
      SELECT 1 FROM events e
      WHERE e.run_id = runs.id AND e.event_type = 'team.plan'
  );
