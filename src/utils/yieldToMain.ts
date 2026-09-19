/** Yield so React can paint between large enqueue drains and long inference steps. */
export function yieldToMainThread(): Promise<void> {
  return new Promise<void>((resolve) => {
    requestAnimationFrame(() => setTimeout(resolve, 0));
  });
}
