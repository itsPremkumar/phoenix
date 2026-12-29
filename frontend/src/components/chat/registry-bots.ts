import type { BotProfile } from "@/types/bots";

/** Bot fields the kanban registry needs, with a visible label for every row. */
export function registryBotOptions(bots: readonly BotProfile[]): Array<{
  name: string;
  display_name: string;
  avatar: string;
}> {
  return bots.map((bot) => ({
    name: bot.name,
    display_name: bot.display_name || bot.name,
    avatar: bot.avatar,
  }));
}
