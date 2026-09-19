/**
 * Generic batch processor for handling continuous streams of items
 * Batches items and calls callback when threshold is reached or timeout occurs
 */
export class BatchProcessor<T> {
  private queue: T[] = [];
  private flushScheduled = false;
  private flushTimeoutId: NodeJS.Timeout | null = null;
  private flushCallback: (items: T[]) => void;
  private flushSize: number;
  private flushDelay: number;

  constructor(options: {
    onFlush: (items: T[]) => void;
    flushSize?: number;
    flushDelay?: number;
  }) {
    this.flushCallback = options.onFlush;
    this.flushSize = options.flushSize || 200;
    this.flushDelay = options.flushDelay || 100;
  }

  /**
   * Add a single item to the batch
   */
  enqueue(item: T): void {
    this.queue.push(item);
    this.checkAndScheduleFlush();
  }

  /**
   * Add multiple items to the batch
   */
  enqueueBatch(items: T[]): void {
    this.queue.push(...items);
    this.checkAndScheduleFlush();
  }

  /**
   * Check if we should flush immediately or schedule
   */
  private checkAndScheduleFlush(): void {
    // If queue exceeded threshold, flush immediately
    if (this.queue.length >= this.flushSize) {
      this.flush();
    } else {
      // Otherwise schedule a delayed flush
      this.scheduleFlush();
    }
  }

  /**
   * Schedule a flush for later
   */
  private scheduleFlush(): void {
    if (this.flushScheduled) {
      return;
    }
    this.flushScheduled = true;
    this.flushTimeoutId = setTimeout(() => {
      this.flush();
    }, this.flushDelay);
  }

  /**
   * Immediately flush the queue
   */
  flush(): void {
    // Clear the scheduled flag and timeout
    this.flushScheduled = false;
    if (this.flushTimeoutId !== null) {
      clearTimeout(this.flushTimeoutId);
      this.flushTimeoutId = null;
    }

    // Only call callback if there's something to flush
    if (this.queue.length === 0) {
      return;
    }

    const items = this.queue;
    this.queue = [];

    try {
      this.flushCallback(items);
    } catch (err) {
      console.error('Error in batch flush callback:', err);
      // Still continue - don't let errors break the processor
    }
  }

  /**
   * Drop queued items that no longer belong (e.g. folder unmounted).
   */
  retain(predicate: (item: T) => boolean): void {
    this.queue = this.queue.filter(predicate);
    if (this.queue.length === 0) {
      this.flushScheduled = false;
      if (this.flushTimeoutId !== null) {
        clearTimeout(this.flushTimeoutId);
        this.flushTimeoutId = null;
      }
    }
  }

  /**
   * Clear the queue and cancel any scheduled flushes
   */
  clear(): void {
    this.queue = [];
    this.flushScheduled = false;
    if (this.flushTimeoutId !== null) {
      clearTimeout(this.flushTimeoutId);
      this.flushTimeoutId = null;
    }
  }

  /**
   * Get current queue size
   */
  size(): number {
    return this.queue.length;
  }

  /**
   * Check if anything is scheduled or queued
   */
  isEmpty(): boolean {
    return this.queue.length === 0 && !this.flushScheduled;
  }
}
