import { useEffect, useState } from "react";
import { onTextIndexChanged, searchImageText } from "../lib/backend";
import { errorText, useApp } from "../app/context";

const MAX_TOKEN_QUERIES = 8;

// Only matched IDs cross IPC. Query individual tokens for short multi-word searches
// so cross-field queries (app/date + OCR word) work without transferring OCR text.
export function useImageText(query: string, enabled: boolean) {
  const { notify } = useApp();
  const [result, setResult] = useState<{ query: string; byToken: Map<string, Set<string>> } | null>(null);
  useEffect(() => {
    setResult(null);
    const lower = query.trim().toLowerCase();
    if (!enabled || !lower) return;
    const tokens = [...new Set(lower.split(/\s+/))];
    const keys =
      tokens.length <= 1 || tokens.length > MAX_TOKEN_QUERIES
        ? [lower]
        : [...new Set([lower, ...tokens])];
    let revision = 0;
    let alive = true;
    let timer = 0;
    const schedule = () => {
      if (!alive) return;
      window.clearTimeout(timer);
      const mine = ++revision;
      timer = window.setTimeout(() => {
        void Promise.all(keys.map(async (key) => [key, new Set(await searchImageText(key))] as const))
          .then((entries) => {
            if (alive && revision === mine) setResult({ query, byToken: new Map(entries) });
          })
          .catch((error) => {
            if (alive && revision === mine) notify(errorText(error), "error");
          });
      }, 180);
    };
    schedule();
    const pending = onTextIndexChanged(schedule);
    return () => {
      alive = false;
      window.clearTimeout(timer);
      void pending.then((off) => off()).catch(() => {});
    };
  }, [query, enabled, notify]);
  return enabled && result?.query === query ? result.byToken : undefined;
}
