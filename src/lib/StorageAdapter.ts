import { IStorageAdapter } from './types';

/**
 * LocalStorage adapter - persists data to browser localStorage
 */
export class LocalStorageAdapter implements IStorageAdapter {
  get<T>(key: string): T | null {
    try {
      const raw = localStorage.getItem(key);
      return raw ? JSON.parse(raw) : null;
    } catch (err) {
      console.warn(`Failed to read storage key "${key}":`, err);
      return null;
    }
  }

  set<T>(key: string, value: T): void {
    try {
      localStorage.setItem(key, JSON.stringify(value));
    } catch (err) {
      console.warn(`Failed to write storage key "${key}":`, err);
    }
  }

  remove(key: string): void {
    try {
      localStorage.removeItem(key);
    } catch (err) {
      console.warn(`Failed to remove storage key "${key}":`, err);
    }
  }

  clear(): void {
    try {
      localStorage.clear();
    } catch (err) {
      console.warn('Failed to clear storage:', err);
    }
  }
}

/**
 * In-memory storage adapter for ephemeral data
 */
export class MemoryStorageAdapter implements IStorageAdapter {
  private data = new Map<string, any>();

  get<T>(key: string): T | null {
    return this.data.get(key) ?? null;
  }

  set<T>(key: string, value: T): void {
    this.data.set(key, value);
  }

  remove(key: string): void {
    this.data.delete(key);
  }

  clear(): void {
    this.data.clear();
  }
}

/**
 * Factory for creating storage adapters
 */
export function createStorageAdapter(type: 'localStorage' | 'memory' = 'localStorage'): IStorageAdapter {
  if (type === 'memory') {
    return new MemoryStorageAdapter();
  }
  return new LocalStorageAdapter();
}
