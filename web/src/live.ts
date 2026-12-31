/** Tells an account's open dashboards that new time arrived. */
export class Live {
  #listeners = new Map<string, Set<() => void>>();

  /** Returns null when this account already has too many pages open. */
  subscribe(account: string, listener: () => void): (() => void) | null {
    const set = this.#listeners.get(account) ?? new Set();
    if (set.size >= 12) return null;
    set.add(listener);
    this.#listeners.set(account, set);
    return () => {
      set.delete(listener);
      if (set.size === 0) this.#listeners.delete(account);
    };
  }

  notify(account: string): void {
    for (const listener of this.#listeners.get(account) ?? []) listener();
  }
}
