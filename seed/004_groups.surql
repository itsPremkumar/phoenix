-- Seed groups and their members.
UPSERT phoenix_group:seed_merge-src SET record_id = 'seed_merge-src', name = 'merge-src', state = 'active', policy = '{}', owner_id = 'local-user', created_at = time::now()::string();
UPSERT member:seed_merge-src_1 SET group_id = 'seed_merge-src', bot_name = 'phoenix', role = 'coordinator', state = 'active', joined_at = time::now()::string();
UPSERT member:seed_merge-src_2 SET group_id = 'seed_merge-src', bot_name = 'coder', role = 'engineer', state = 'active', joined_at = time::now()::string();
UPSERT member:seed_merge-src_3 SET group_id = 'seed_merge-src', bot_name = 'reviewer', role = 'reviewer', state = 'active', joined_at = time::now()::string();
UPSERT phoenix_group:seed_merge-dst SET record_id = 'seed_merge-dst', name = 'merge-dst', state = 'active', policy = '{}', owner_id = 'local-user', created_at = time::now()::string();
UPSERT member:seed_merge-dst_1 SET group_id = 'seed_merge-dst', bot_name = 'phoenix', role = 'coordinator', state = 'active', joined_at = time::now()::string();
UPSERT member:seed_merge-dst_2 SET group_id = 'seed_merge-dst', bot_name = 'reviewer', role = 'reviewer', state = 'active', joined_at = time::now()::string();
