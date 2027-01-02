import type { Accessor } from "nsh";

/**
 * Signals are writable by default. The store exposes only their accessors so
 * TSX components read reactive state and send changes through owner commands.
 */
type ReadonlyMember<T> =
  T extends ((...args: never[]) => infer Value) & {
    set: (...args: never[]) => unknown;
    update: (...args: never[]) => unknown;
  }
    ? Accessor<Value>
    : T;

export type PublicState<T> = {
  readonly [K in keyof T]: ReadonlyMember<T[K]>;
};

type SignalValue<S> = S extends (...args: never[]) => infer Value ? Value : never;

type WritableSignalMember<S> =
  S extends (...args: never[]) => unknown
    ? S extends {
        set: (...args: never[]) => unknown;
        update: (...args: never[]) => unknown;
      }
      ? {
          set: (value: SignalValue<S>) => void;
          update: (update: (value: SignalValue<S>) => SignalValue<S>) => void;
        }
      : never
    : never;

/** Writable capabilities stay private to the state owner. */
export type StateCommands<T> = {
  readonly [K in keyof T as WritableSignalMember<T[K]> extends never ? never : K]: WritableSignalMember<T[K]>;
};

type WritableSignalLike = ((...args: never[]) => unknown) & {
  set: (...args: never[]) => unknown;
  update: (...args: never[]) => unknown;
};

function isWritableSignal(value: unknown): value is WritableSignalLike {
  return typeof value === "function"
    && "set" in value
    && typeof value.set === "function"
    && "update" in value
    && typeof value.update === "function";
}

export function toPublicState<T extends object>(state: T): PublicState<T> {
  const view: Record<PropertyKey, unknown> = {};
  for (const key of Reflect.ownKeys(state)) {
    const value = Reflect.get(state, key);
    view[key] = isWritableSignal(value) ? () => value() : value;
  }
  return view as PublicState<T>;
}

export function createStateCommands<T extends object>(state: T): StateCommands<T> {
  const commands: Record<PropertyKey, unknown> = {};
  for (const key of Reflect.ownKeys(state)) {
    const value = Reflect.get(state, key);
    if (!isWritableSignal(value)) continue;
    const writable = value as unknown as {
      set: (next: unknown) => void;
      update: (update: (current: unknown) => unknown) => void;
    };
    commands[key] = {
      set: (next: unknown) => writable.set(next),
      update: (update: (current: unknown) => unknown) => writable.update(update),
    };
  }
  return commands as StateCommands<T>;
}
