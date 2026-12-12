import { useEffect, useState } from "react";
import {
  getRecordingStatus,
  onRecordingChanged,
} from "../lib/backend";
import type { RecordingStatus } from "../types";

const idle: RecordingStatus = { active: false, target: null, startedAt: null };

function sameRecordingStatus(left: RecordingStatus, right: RecordingStatus): boolean {
  return (
    left.active === right.active &&
    left.transitioning === right.transitioning &&
    left.target === right.target &&
    left.startedAt === right.startedAt &&
    left.message === right.message
  );
}

export function useRecordingStatus() {
  const [status, setStatus] = useState<RecordingStatus>(idle);
  useEffect(() => {
    let active = true;
    let observedEvent = false;
    function update(value: RecordingStatus) {
      if (!active) return;
      const next = value ?? idle;
      setStatus((current) => (sameRecordingStatus(current, next) ? current : next));
    }
    const listener = onRecordingChanged((value) => {
      observedEvent = true;
      update(value);
    });
    void listener.then(() => {
      if (active && !observedEvent) {
        return getRecordingStatus().then((value) => {
          if (!observedEvent) update(value);
        });
      }
    }).catch(() => {});
    return () => {
      active = false;
      void listener.then((off) => off()).catch(() => {});
    };
  }, []);
  return status;
}


