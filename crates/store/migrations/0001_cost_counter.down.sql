-- Roles and extensions stay: the infrastructure and other schemas may rely on them.
SELECT cron.unschedule(jobid) FROM cron.job WHERE jobname = 'partman-maintenance';
DELETE FROM partman.part_config WHERE parent_table = 'public.cost_counter';
DROP TABLE IF EXISTS partman.template_public_cost_counter;
DROP TABLE cost_counter;
