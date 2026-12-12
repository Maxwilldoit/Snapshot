import { useEffect, useState } from "react";
import { onTextIndexChanged, searchImageText } from "../lib/backend";
import { errorText, useApp } from "../app/context";

// Only matched IDs cross IPC. Keep the immediate app/date search responsive.
export function useImageText(query: string, enabled: boolean) {
  const { notify } = useApp();
  const [result, setResult] = useState<{ query: string; ids: Set<string> } | null>(null);
  useEffect(() => {
    setResult(null);
    if (!enabled || !query.trim()) return;
    let revision = 0;
    let alive = true;
    let timer = 0;
    const schedule = () => {
      if (!alive) return;
      window.clearTimeout(timer);
      const mine = ++revision;
      timer = window.setTimeout(() => {
        void searchImageText(query)
          .then((ids) => {
            if (alive && revision === mine) setResult({ query, ids: new Set(ids) });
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
  return enabled && result?.query === query ? result.ids : undefined;
}
