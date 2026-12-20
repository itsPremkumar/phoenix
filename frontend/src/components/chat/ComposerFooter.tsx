"use client";

/**
 * The composer footer, moved out of `ChatView` unchanged.
 *
 * It docks the swarm run card and preflight above the composer, shows the
 * project this conversation belongs to, and wires the composer itself. Every
 * value and setter still belongs to the shell - this module only lays them out,
 * so the send path and its guards stay in `ChatView`.
 */

import type { Dispatch, SetStateAction } from "react";
import { ChevronRight, FolderOpen } from "lucide-react";
import dynamic from "@/lib/dynamic";
import { Composer } from "@/components/Composer";
import { DEFAULT_EFFORT, reconcileEffortForModel, type EffortChoice } from "@/lib/reasoning-effort";
import { errMsg } from "@/lib/http";
import { fetchAvailableModels } from "@/lib/api";
import { cancelSpeech } from "@/lib/speech";
import type { AIModel } from "@/types/chat";
import type { BotProfile } from "@/types/bots";
import type { Project } from "@/lib/projects";
import type { WorkspaceView } from "@/lib/workspace-view";
import type { FreeProviderHealth } from "@/lib/freeModels";
import type { MentionAgent } from "@/lib/agent-mentions";
import type { QueuedSend } from "@/components/chat/composer/queued-send";
import type { SlashCommand } from "@/lib/commands";
import type { InspectorTab } from "@/lib/project-hub";

// Swarm feedback only mounts while a swarm is selected or a dispatched swarm
// is being followed; the plain chat composer never renders either.
const SwarmRunCard = dynamic(
  () => import("@/components/chat/swarm/SwarmRunCard").then((m) => ({ default: m.SwarmRunCard })),
  { loading: () => null },
);
const SwarmPreflight = dynamic(
  () => import("@/components/chat/swarm/SwarmPreflight").then((m) => ({ default: m.SwarmPreflight })),
  { loading: () => null },
);
// The full swarm monitor is disclosed from the run card, never on first paint.
const SwarmRunBoard = dynamic(
  () => import("@/components/SwarmRunBoard").then((m) => ({ default: m.SwarmRunBoard })),
  { loading: () => null },
);

export interface ComposerFooterProps {
  pinnedSwarmId: string | null;
  swarmBoardOpen: boolean;
  setOpenSwarmBoardFor: Dispatch<SetStateAction<string | null>>;
  handleViewChange: (nextView: WorkspaceView) => void;
  swarmModeEnabled: boolean;
  input: string;
  swarmMode: string;
  swarmConcurrency: number;
  activeProject: Project | null;
  activeProjectId: string | null;
  openProjectDetails: (projectId: string, tab?: InspectorTab) => void;
  activeBot: BotProfile | null;
  setInput: Dispatch<SetStateAction<string>>;
  handleSubmit: () => void;
  handleStop: () => Promise<void>;
  isLoading: boolean;
  delegationMode: string;
  setDelegationMode: Dispatch<SetStateAction<string>>;
  setView: (next: WorkspaceView, explicit?: Readonly<Record<string, string>>) => void;
  subagentConcurrency: number;
  setSubagentConcurrency: Dispatch<SetStateAction<number>>;
  subagentTotal: number;
  setSubagentTotal: Dispatch<SetStateAction<number>>;
  setSwarmModeEnabled: Dispatch<SetStateAction<boolean>>;
  setSwarmMode: Dispatch<SetStateAction<string>>;
  setSwarmConcurrency: Dispatch<SetStateAction<number>>;
  models: AIModel[];
  selectedModel: string;
  setSelectedModel: Dispatch<SetStateAction<string>>;
  setReasoningEffort: Dispatch<SetStateAction<EffortChoice>>;
  reasoningEffort: EffortChoice;
  persistComposerPreference: (
    previous: { model: string; effort: EffortChoice },
    payload: { selected_model: string; reasoning_effort: string | null },
  ) => Promise<void>;
  effortLadder: readonly string[];
  effortLabels: Readonly<Record<string, string>>;
  handlePolish: () => Promise<void>;
  polishing: boolean;
  handleAttach: (files: FileList | File[]) => Promise<void>;
  uploading: boolean;
  flash: (message: string) => void;
  handleVoiceTranscript: (text: string) => Promise<void>;
  voiceConversationEnabled: boolean;
  view: WorkspaceView;
  activeThreadId: string | null;
  voiceTurnActive: boolean;
  voiceResumeToken: number;
  voiceConversationEnabledRef: { current: boolean };
  setVoiceConversationEnabled: Dispatch<SetStateAction<boolean>>;
  freeNote: string | null;
  freeProviders: FreeProviderHealth[];
  freeReadError: string | null;
  refreshFreeCatalog: () => Promise<void>;
  freeRefreshing: boolean;
  setSettingsInitialTab: Dispatch<
    SetStateAction<"general" | "models" | "connectivity" | "appearance" | "diagnostics">
  >;
  setModels: Dispatch<SetStateAction<AIModel[]>>;
  slashCommands: SlashCommand[];
  slashCommandsError: string | null;
  mentionAgents: MentionAgent[];
  mentionAgentsState: "loading" | "ready" | "unavailable";
  botsError: string | null;
  switchAgentFromTag: (handle: string) => void;
  /** Messages kept from a busy run, in dispatch order. */
  queuedSends: QueuedSend[];
  /** Drop one queued message before it is sent. */
  onCancelQueuedSend: (id: string) => void;
}

export function ComposerFooter({
  pinnedSwarmId,
  swarmBoardOpen,
  setOpenSwarmBoardFor,
  handleViewChange,
  swarmModeEnabled,
  input,
  swarmMode,
  swarmConcurrency,
  activeProject,
  activeProjectId,
  openProjectDetails,
  activeBot,
  setInput,
  handleSubmit,
  handleStop,
  isLoading,
  delegationMode,
  setDelegationMode,
  setView,
  subagentConcurrency,
  setSubagentConcurrency,
  subagentTotal,
  setSubagentTotal,
  setSwarmModeEnabled,
  setSwarmMode,
  setSwarmConcurrency,
  models,
  selectedModel,
  setSelectedModel,
  setReasoningEffort,
  reasoningEffort,
  persistComposerPreference,
  effortLadder,
  effortLabels,
  handlePolish,
  polishing,
  handleAttach,
  uploading,
  flash,
  handleVoiceTranscript,
  voiceConversationEnabled,
  view,
  activeThreadId,
  voiceTurnActive,
  voiceResumeToken,
  voiceConversationEnabledRef,
  setVoiceConversationEnabled,
  freeNote,
  freeProviders,
  freeReadError,
  refreshFreeCatalog,
  freeRefreshing,
  setSettingsInitialTab,
  setModels,
  slashCommands,
  slashCommandsError,
  mentionAgents,
  mentionAgentsState,
  botsError,
  switchAgentFromTag,
  queuedSends,
  onCancelQueuedSend,
}: ComposerFooterProps) {
  // The composer's attach props are void-typed, so the upload's rejection is
  // routed to the same flash line the upload path already reports through.
  const attachFiles = (files: FileList | File[]) => {
    void handleAttach(files).catch((error: unknown) => flash(errMsg(error)));
  };

  return (
    <>
                          {/* Composer */}
                    {/* On an iPhone the home indicator sits over the bottom ~34px, and a
            fixed `pb-3` put the composer's send button underneath it. The
            inset is read from the viewport so the bar clears the indicator
            without padding it on devices that have none. Below `md` the
            collapsed roster is the bottom navigation, so the composer also
            clears its 56px bar + inset. */}
                    <footer className="shrink-0 pb-[calc(0.75rem+env(safe-area-inset-bottom))] max-md:pb-[calc(4rem+env(safe-area-inset-bottom))]">
                      {/* Swarm feedback, docked above the composer. The run card
                          follows the swarm this chat dispatched and keeps the
                          full monitor behind a disclosure; the preflight
                          describes the next send while Swarm is selected. Both
                          are display only - the dispatch stays in
                          `buildSwarmSendRequest`. */}
                      <div className="max-w-4xl mx-auto px-3">
                        <SwarmRunCard
                          swarmId={pinnedSwarmId}
                          boardOpen={swarmBoardOpen}
                          onToggleBoard={() =>
                            setOpenSwarmBoardFor((current) =>
                              current === pinnedSwarmId ? null : pinnedSwarmId,
                            )
                          }
                          onOpenTeamOps={() => handleViewChange("team")}
                        >
                          {swarmBoardOpen && (
                            <SwarmRunBoard swarmId={pinnedSwarmId ?? undefined} onOpenTeamOps={() => handleViewChange("team")} />
                          )}
                        </SwarmRunCard>
                        {swarmModeEnabled && (
                          <SwarmPreflight
                            prompt={input}
                            mode={swarmMode}
                            concurrency={swarmConcurrency}
                          />
                        )}
                      </div>
                      {/*
                        The project this conversation belongs to, with a way out
                        to the whole of it. It sits at the *bottom*, where the
                        conversation is being read: the header's project chip
                        only toggles the inspector beside the transcript, so
                        from inside a project-scoped chat there was previously no
                        route to the project's staff, crew, runs or health at
                        all. The raw id is used when the name could not be
                        resolved — an unresolved project can still be opened by
                        id, and hiding the link would be the one case where the
                        operator most needs it.
                      */}
                      {(activeProject || activeProjectId) && (
                        <div className="flex items-center gap-1.5 flex-wrap pb-2 text-[11px] text-muted-foreground">
                          <FolderOpen className="size-3 shrink-0" aria-hidden="true" />
                          <span className="truncate max-w-48" title={activeProjectId ? `Project id: ${activeProjectId}` : undefined}>
                            {activeProject?.name || activeProjectId}
                          </span>
                          <span aria-hidden="true">·</span>
                          <button
                            type="button"
                            onClick={() => activeProjectId && openProjectDetails(activeProjectId)}
                            disabled={!activeProjectId}
                            className="inline-flex items-center gap-1 font-semibold text-primary hover:underline cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed"
                            title="Open this project's staff, crew, runs, memory and health"
                          >
                            View full project details <ChevronRight className="size-3" aria-hidden="true" />
                          </button>
                        </div>
                      )}
                      <Composer
                        {...(activeBot
                          ? { botDisplayName: activeBot.display_name || activeBot.name }
                          : {})}
                        input={input}
                        setInput={setInput}
                        onSubmit={handleSubmit}
                        onStop={() => {
                          void handleStop();
                        }}
                        isLoading={isLoading}
                        delegationMode={delegationMode}
                        onDelegationModeChange={setDelegationMode}
                // Arena / dynamic workflow / council own their own runs, so the
                // picker navigates to the surface that configures them instead
                // of pretending they are this run's delegation mode.
                onDelegationEngineChange={(target) => setView(target as WorkspaceView)}
                        subagentConcurrency={subagentConcurrency}
                        onSubagentConcurrencyChange={setSubagentConcurrency}
                        subagentTotal={subagentTotal}
                        onSubagentTotalChange={setSubagentTotal}
  swarmModeEnabled={swarmModeEnabled}
  onSwarmModeEnabledChange={setSwarmModeEnabled}
  swarmMode={swarmMode}
  onSwarmModeChange={setSwarmMode}
  swarmConcurrency={swarmConcurrency}
  onSwarmConcurrencyChange={setSwarmConcurrency}
                        models={models}
                        selectedModel={selectedModel}
                        onSelectModel={(m) => {
                          const previous = { model: selectedModel, effort: reasoningEffort };
                          setSelectedModel((current) => {
                            if (m !== current) {
                              setReasoningEffort((effort) =>
                                reconcileEffortForModel(
                                  effort,
                                  models.find((x) => x.id === m) ?? null,
                                ),
                              );
                            }
                            return m;
                          });
                          void persistComposerPreference(previous, {
                            selected_model: m,
                            reasoning_effort: reasoningEffort === DEFAULT_EFFORT ? null : reasoningEffort,
                          });
                        }}
                        effort={reasoningEffort}
                        onEffortChange={(next) => {
                          const previous = { model: selectedModel, effort: reasoningEffort };
                          setReasoningEffort(next);
                          void persistComposerPreference(previous, {
                            selected_model: selectedModel,
                            reasoning_effort: next === DEFAULT_EFFORT ? null : next,
                          });
                        }}
                        effortLadder={effortLadder}
                        effortLabels={effortLabels}
                        onPolish={() => {
                          void handlePolish();
                        }}
                        polishing={polishing}
                        onAttach={attachFiles}
                        uploading={uploading}
                        onPasteFiles={attachFiles}
                        onDictate={() =>
                          flash("Dictation inserted — review and send.")
                        }
                        onVoiceTranscript={(text) => {
                          void handleVoiceTranscript(text);
                        }}
                        voiceConversationEnabled={voiceConversationEnabled}
                        voiceConversationScopeKey={`${view}:${activeThreadId || "new"}`}
                        voiceConversationTurnActive={voiceTurnActive}
                        voiceResumeToken={voiceResumeToken}
                        onVoiceConversationStateChange={(active) => {
                          voiceConversationEnabledRef.current = active;
                          setVoiceConversationEnabled(active);
                          if (!active) cancelSpeech();
                        }}
                        freeNote={freeNote}
                        freeProviders={freeProviders}
                        freeReadError={freeReadError}
                        onRefreshFree={refreshFreeCatalog}
                        refreshingFree={freeRefreshing}
                        onOpenModelSettings={() => {
                          setSettingsInitialTab("models");
                          setView("settings");
                        }}
                        onModelsUpdated={async () => {
                          const mList = await fetchAvailableModels();
                          setModels(mList);
                          flash(
                            "Models updated with new API key configuration.",
                          );
                        }}
                        slashCommands={slashCommands}
                        slashCommandsError={slashCommandsError}
                        mentionAgents={mentionAgents}
                        mentionAgentsState={mentionAgentsState}
                        mentionAgentsError={botsError}
                        activeAgentHandle={activeBot?.name ?? null}
                        onMentionSwitchAgent={switchAgentFromTag}
                        queuedSends={queuedSends}
                        onCancelQueuedSend={onCancelQueuedSend}
                      />
                    </footer>
    </>
  );
}
