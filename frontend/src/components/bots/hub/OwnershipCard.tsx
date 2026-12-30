"use client";

/**
 * The Overview's Ownership card.
 *
 * Every row comes from `bot-hub-reads.ts`: a measured value, or an explicit
 * "not reported"/"not available yet" sentence with its reason. The learning
 * ledger is the one owned resource with a live per-bot route, so it is read
 * here (`GET /api/bots/{bot_id}/learning/ledger`) with its own independent
 * state - a learning-store failure must not blank the profile's other rows.
 */

import { Btn } from "@/components/ui";
import { fetchBotLearningLedger } from "@/lib/bot-detail";
import { type HubRead, type LearningLedgerSummary, ownershipRows } from "@/lib/bot-hub-reads";
import { useAsyncRead } from "@/lib/use-async-read";

import { OwnedResource } from "../detail-primitives";
import { AgentHubCard } from "./AgentHubCard";

export function OwnershipCard({
  title,
  profileId,
  memory,
  skills,
  mcpServers,
  delegation,
}: {
  /** The section title, owned by the hub's information architecture. */
  title: string;
  profileId: string | null;
  memory: string | null;
  skills: string | null;
  mcpServers: string | null;
  delegation: string | null;
}) {
  // The learning partition is keyed by the bot's record id, so the read is
  // gated on having one - an unaddressed route stays "not reported", never a
  // request for an empty id.
  const learning = useAsyncRead({
    load: () => fetchBotLearningLedger(profileId ?? ""),
    deps: [profileId],
    enabled: profileId !== null,
  });

  const learningRead: HubRead<LearningLedgerSummary> =
    profileId === null
      ? { state: "idle" }
      : learning.read.state === "ok"
        ? { state: "ok", value: learning.read.value }
        : learning.read.state === "error"
          ? { state: "error", reason: learning.read.reason }
          : { state: "loading" };

  const rows = ownershipRows({
    profileId,
    memory,
    skills,
    mcpServers,
    delegation,
    learning: learningRead,
  });

  return (
    <AgentHubCard title={title} span>
      <dl className="grid gap-x-6 gap-y-2 sm:grid-cols-2">
        {rows.map((row) => (
          <OwnedResource
            key={row.resource}
            resource={row.resource}
            value={row.value}
            source={row.source}
          />
        ))}
      </dl>
      {learning.read.state === "error" && (
        <div className="mt-2">
          <Btn variant="ghost" onClick={() => learning.reload()}>
            Retry the learning ledger
          </Btn>
        </div>
      )}
      <p className="mt-2 text-xs text-muted-foreground">
        Every row is this bot&apos;s own scope or a disclosed cap. &ldquo;not reported&rdquo; means
        the Gateway sent no value for it - it is never an empty or zero default.
      </p>
    </AgentHubCard>
  );
}
