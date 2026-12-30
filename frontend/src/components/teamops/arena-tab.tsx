"use client";

import { Swords } from "lucide-react";
import { ArenaPanel } from "@/components/teamops/arena-panel";
import { OpsCard } from "@/components/teamops/shared";

/** The Arena subtab: one comparison run through the arena panel. */
export function ArenaTab() {
  return (
    <div role="tabpanel" aria-label="Arena" className="focus-visible:outline-none">
      <OpsCard
        id="teamops-arena"
        title="Arena"
        description="Compare agent profiles by running one task through the arena."
        icon={<Swords className="size-4" />}
      >
        <ArenaPanel />
      </OpsCard>
    </div>
  );
}
