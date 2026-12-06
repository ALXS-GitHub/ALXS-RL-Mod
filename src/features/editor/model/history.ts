/**
 * Undo/redo for the layer document. Pure reducer: continuous edits (drags,
 * sliders) are `transient` and coalesce into one step, committed when the
 * gesture ends.
 */

export const HISTORY_LIMIT = 100;

export interface History<T> {
  past: T[];
  present: T;
  future: T[];
  /** State before the transient edit in progress, if any. */
  pending: T | null;
}

export type HistoryAction<T> =
  | { type: "set"; value: T; transient?: boolean }
  /** Like `set`, computed from the current value (safe with rapid events). */
  | { type: "update"; fn: (prev: T) => T; transient?: boolean }
  | { type: "commit" }
  | { type: "undo" }
  | { type: "redo" }
  | { type: "reset"; value: T };

export function initHistory<T>(value: T): History<T> {
  return { past: [], present: value, future: [], pending: null };
}

function pushPast<T>(past: T[], value: T): T[] {
  const next = [...past, value];
  return next.length > HISTORY_LIMIT ? next.slice(next.length - HISTORY_LIMIT) : next;
}

export function historyReducer<T>(state: History<T>, action: HistoryAction<T>): History<T> {
  switch (action.type) {
    case "set": {
      if (action.value === state.present) return state;
      if (action.transient) {
        return { ...state, present: action.value, pending: state.pending ?? state.present };
      }
      return {
        past: pushPast(state.past, state.pending ?? state.present),
        present: action.value,
        future: [],
        pending: null,
      };
    }
    case "update":
      return historyReducer(state, {
        type: "set",
        value: action.fn(state.present),
        transient: action.transient,
      });
    case "commit": {
      if (state.pending === null) return state;
      if (state.pending === state.present) return { ...state, pending: null };
      return { past: pushPast(state.past, state.pending), present: state.present, future: [], pending: null };
    }
    case "undo": {
      // An unfinished gesture is committed first, then undone.
      const s = historyReducer(state, { type: "commit" });
      const prev = s.past[s.past.length - 1];
      if (prev === undefined) return s;
      return { past: s.past.slice(0, -1), present: prev, future: [s.present, ...s.future], pending: null };
    }
    case "redo": {
      const s = historyReducer(state, { type: "commit" });
      const [next, ...rest] = s.future;
      if (next === undefined) return s;
      return { past: pushPast(s.past, s.present), present: next, future: rest, pending: null };
    }
    case "reset":
      return initHistory(action.value);
  }
}

export const canUndo = <T>(h: History<T>) => h.past.length > 0 || h.pending !== null;
export const canRedo = <T>(h: History<T>) => h.future.length > 0;
