type Args = Record<string, unknown> | undefined;

type TauriInternals = { runCallback: (id: number, data: unknown) => void };

/**
 * The event plugin commands, so `emit` in the demo reaches the app's `listen`.
 * `mockIPC({ shouldMockEvents: true })` does this too, but its `unlisten` reads `id`
 * where the API sends `eventId`, so it never removes a listener and logs a warning for
 * each dead one.
 */
export function createEventHandlers(): Record<string, (args: Args) => unknown> {
  const listeners = new Map<string, number[]>();
  const internals = () =>
    (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__;

  return {
    "plugin:event|listen": (args) => {
      const event = String(args?.event);
      const handler = Number(args?.handler);
      listeners.set(event, [...(listeners.get(event) ?? []), handler]);
      return handler;
    },
    "plugin:event|unlisten": (args) => {
      const event = String(args?.event);
      const id = Number(args?.eventId);
      listeners.set(
        event,
        (listeners.get(event) ?? []).filter((handler) => handler !== id),
      );
      return null;
    },
    "plugin:event|emit": (args) => {
      const event = String(args?.event);
      for (const handler of listeners.get(event) ?? []) {
        internals().runCallback(handler, { event, id: handler, payload: args?.payload });
      }
      return null;
    },
  };
}
