import { useEffect, useState } from "react";
import { runningTime } from "./writing-words";

/** The time since an attempt started. It ticks alone, so nothing else re-renders. */
export function RunningTime({
  since,
  className,
}: {
  since: string;
  className?: string;
}) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <time className={className} dateTime={since}>
      {runningTime(since, now)}
    </time>
  );
}
