import { useCallback, useEffect, useRef, useState } from "react";
import type { SessionStatus } from "./ipc";

/** Seconds before each automatic attempt; its length is how many attempts are made. */
export const RECONNECT_DELAYS = [5, 10, 20, 30, 30];

/** The backend's error kind for a connected session that lost its connection (ssh/client.rs). */
export const CONNECTION_LOST = "connection_lost";

/** Failures that may pass by themselves: the server is unreachable, or a serial adapter is still unplugged (serial.rs). */
const MAY_PASS = ["network", "port_unavailable"];

export interface ReconnectCountdown {
  /** 1-based number of the attempt being counted down to. */
  attempt: number;
  total: number;
  secondsLeft: number;
}

/** What a session status means for automatic reconnecting, given the attempts already made
 * since the connection was lost (0: none under way). A drop starts over; while reconnecting,
 * a network failure (the server is still unreachable) tries again. Anything else, such as a
 * sign-in prompt, a rejected host key or a normal disconnect, stops. Connecting states keep
 * the current attempt going. */
export function reconnectAction(s: SessionStatus, attemptsMade: number): "start" | "retry" | "stop" | "keep" {
  if (s.state === "connecting" || s.state === "hostKey" || s.state === "authenticating") return "keep";
  if (s.state !== "error") return "stop";
  if (s.error.kind === CONNECTION_LOST) return "start";
  if (MAY_PASS.includes(s.error.kind) && attemptsMade > 0) return attemptsMade < RECONNECT_DELAYS.length ? "retry" : "stop";
  return "stop";
}

/** Automatic reconnect after a dropped session: counts down, then calls `reconnect`, backing
 * off over RECONNECT_DELAYS. Feed it every status with `onStatus`. Nothing here keeps a secret:
 * a reconnect uses the stored one, or the tab asks for it and the countdown stops. */
export function useAutoReconnect(reconnect: () => void, enabled = true) {
  const reconnectRef = useRef(reconnect);
  const enabledRef = useRef(enabled);
  useEffect(() => {
    reconnectRef.current = reconnect;
    enabledRef.current = enabled;
  });
  const attemptsRef = useRef(0);
  const timerRef = useRef<number | null>(null);
  const [countdown, setCountdown] = useState<ReconnectCountdown | null>(null);

  const stopTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setCountdown(null);
  }, []);

  /** Stops the countdown and forgets the attempts made; true if a countdown was running. */
  const cancel = useCallback((): boolean => {
    const running = timerRef.current !== null;
    stopTimer();
    attemptsRef.current = 0;
    return running;
  }, [stopTimer]);

  /** Makes the attempt now instead of waiting; the attempts made so far still count. */
  const now = useCallback(() => {
    if (timerRef.current === null) return;
    stopTimer();
    reconnectRef.current();
  }, [stopTimer]);

  const schedule = useCallback(() => {
    stopTimer();
    const attempt = attemptsRef.current;
    attemptsRef.current = attempt + 1;
    let left = RECONNECT_DELAYS[attempt] ?? 30;
    const total = RECONNECT_DELAYS.length;
    setCountdown({ attempt: attempt + 1, total, secondsLeft: left });
    timerRef.current = window.setInterval(() => {
      left -= 1;
      if (left > 0) setCountdown({ attempt: attempt + 1, total, secondsLeft: left });
      else now();
    }, 1000);
  }, [now, stopTimer]);

  /** Returns what happened, so the tab can say so. */
  const onStatus = useCallback(
    (s: SessionStatus): "start" | "retry" | "stop" | "keep" => {
      const action = enabledRef.current ? reconnectAction(s, attemptsRef.current) : "stop";
      if (action === "start") {
        attemptsRef.current = 0;
        schedule();
      } else if (action === "retry") {
        schedule();
      } else if (action === "stop") {
        cancel();
      }
      return action;
    },
    [cancel, schedule],
  );

  useEffect(() => stopTimer, [stopTimer]);

  return { countdown, onStatus, cancel, now };
}
