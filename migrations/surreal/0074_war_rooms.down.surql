-- 0074_war_rooms (down)
-- Back up before rollback: this removes copied and newly-created deliberation data.
REMOVE TABLE IF EXISTS war_room_contribution;
REMOVE TABLE IF EXISTS war_room;
