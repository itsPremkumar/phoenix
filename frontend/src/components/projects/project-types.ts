export interface ProjectBot {
  name: string;
  display_name: string;
}

/**
 * One conversation row of a project's list.
 *
 * Built from both reads: the project's own record is the project-wide
 * authority, and the workspace thread list fills in rows (and bot metadata) it
 * has not loaded yet. `messageCount` is null when no read reported a count -
 * never zero, which is a measured empty conversation.
 */
export interface ProjectConversationListRow {
  threadId: string;
  title: string;
  botName: string | null;
  messageCount: number | null;
  updatedAt: string;
  /** Whether the project's own record carries this conversation. */
  recorded: boolean;
}
