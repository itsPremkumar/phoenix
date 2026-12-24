"use client";

/**
 * The Organization tab's Swarms card.
 *
 * `GET /api/swarms` is a real route, so the list is read; it carries no
 * members, and a swarm's membership is answered only by
 * `GET /api/swarms/{id}` - which this page deliberately does not fan out
 * over. The card therefore states "not reported" with the count (or the
 * failure), instead of a null row that could read as "in no swarm".
 */

import { Btn } from "@/components/ui";
import { swarmMembershipReading } from "@/lib/bot-hub-reads";
import { listSwarms } from "@/lib/teamops";
import { useAsyncRead } from "@/lib/use-async-read";

import { Row } from "../detail-primitives";
import { AgentHubCard } from "./AgentHubCard";

export function SwarmMembershipCard({ title }: { title: string }) {
  const swarms = useAsyncRead({ load: () => listSwarms(), deps: [] });
  const reading = swarmMembershipReading(
    swarms.read.state === "ok"
      ? { state: "ok", value: swarms.read.value }
      : swarms.read.state === "error"
        ? { state: "error", reason: swarms.read.reason }
        : { state: "loading" },
  );

  return (
    <AgentHubCard title={title}>
      <Row label="Swarm membership" value={reading} />
      {swarms.read.state === "error" && (
        <div className="mt-1">
          <Btn variant="ghost" onClick={() => swarms.reload()}>
            Retry the swarm list
          </Btn>
        </div>
      )}
    </AgentHubCard>
  );
}
