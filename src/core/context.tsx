import { createContext, useContext } from 'react';
import type { WorkspaceService } from './contracts';
import type { Snapshot } from './models';
export interface WorkspaceContextValue { service: WorkspaceService; data: Snapshot; reload: () => Promise<void>; notify: (message: string, error?: boolean) => void; navigate: (page: string) => void; }
export const WorkspaceContext = createContext<WorkspaceContextValue>(null!);
export function useWorkspace() { return useContext(WorkspaceContext); }
