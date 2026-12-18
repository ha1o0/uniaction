import type { RuntimeAdapter } from '../contracts';
import { tauriRuntime } from './tauri';
import { httpRuntime } from './http';
export const runtime: RuntimeAdapter = '__TAURI_INTERNALS__' in window ? tauriRuntime : httpRuntime;
