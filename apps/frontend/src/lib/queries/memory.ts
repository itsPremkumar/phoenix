import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  fetchMemory,
  fetchMemoryStatus,
  fetchCognitiveOverview,
  fetchWorkingMemory,
  fetchEpisodicMemory,
  fetchSemanticGraph,
  fetchProceduralSkills,
  fetchProspectiveMemory,
  addFact,
  deleteFact,
  reloadMemory,
} from "../memory";

/**
 * TanStack Query hooks for the memory surface.
 *
 * These wrap the imperative clients in `memory.ts` so components get caching,
 * deduplication, and automatic refetching without hand-rolled state. The
 * clients themselves are unchanged; this file is the migration pattern for
 * the other surfaces.
 */

export const memoryKeys = {
  all: ["memory"] as const,
  facts: () => [...memoryKeys.all, "facts"] as const,
  status: () => [...memoryKeys.all, "status"] as const,
  cognitive: () => [...memoryKeys.all, "cognitive"] as const,
  working: () => [...memoryKeys.all, "working"] as const,
  episodic: () => [...memoryKeys.all, "episodic"] as const,
  semantic: () => [...memoryKeys.all, "semantic"] as const,
  procedural: () => [...memoryKeys.all, "procedural"] as const,
  prospective: () => [...memoryKeys.all, "prospective"] as const,
};

export function useMemoryFacts() {
  return useQuery({ queryKey: memoryKeys.facts(), queryFn: fetchMemory });
}

export function useMemoryStatus() {
  return useQuery({ queryKey: memoryKeys.status(), queryFn: fetchMemoryStatus });
}

export function useCognitiveOverview() {
  return useQuery({ queryKey: memoryKeys.cognitive(), queryFn: fetchCognitiveOverview });
}

export function useWorkingMemory() {
  return useQuery({ queryKey: memoryKeys.working(), queryFn: fetchWorkingMemory });
}

export function useEpisodicMemory() {
  return useQuery({ queryKey: memoryKeys.episodic(), queryFn: fetchEpisodicMemory });
}

export function useSemanticGraph() {
  return useQuery({ queryKey: memoryKeys.semantic(), queryFn: fetchSemanticGraph });
}

export function useProceduralSkills() {
  return useQuery({ queryKey: memoryKeys.procedural(), queryFn: fetchProceduralSkills });
}

export function useProspectiveMemory() {
  return useQuery({ queryKey: memoryKeys.prospective(), queryFn: fetchProspectiveMemory });
}

export function useAddFact() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: addFact,
    onSuccess: () => qc.invalidateQueries({ queryKey: memoryKeys.facts() }),
  });
}

export function useDeleteFact() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: deleteFact,
    onSuccess: () => qc.invalidateQueries({ queryKey: memoryKeys.facts() }),
  });
}

export function useReloadMemory() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: reloadMemory,
    onSuccess: () => qc.invalidateQueries({ queryKey: memoryKeys.all }),
  });
}