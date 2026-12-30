import { ScrollShadow } from "@heroui/react";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";

type MarqueePhase =
  | "idle-start"
  | "scrolling"
  | "idle-end"
  | "fading-out"
  | "resetting"
  | "fading-in";

const IDLE_START_MS = 3000;
const END_HOLD_MS = 3000;
const FADE_DURATION_MS = 650;
const SCROLL_SPEED_PX_PER_SEC = 28;
const MIN_SCROLL_DURATION_MS = 2400;

interface MarqueeTextProps {
  measureKey: string;
  className?: string;
  children: ReactNode;
}

export function MarqueeText({ measureKey, className = "", children }: MarqueeTextProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLSpanElement>(null);

  const [overflowPx, setOverflowPx] = useState(0);
  const [phase, setPhase] = useState<MarqueePhase>("idle-start");

  // Reset cycle whenever the displayed text changes.
  useLayoutEffect(() => {
    if (containerRef.current) {
      containerRef.current.scrollLeft = 0;
    }
    setPhase("idle-start");
  }, [measureKey]);

  // Measure horizontal overflow and react to layout/font changes.
  useLayoutEffect(() => {
    const container = containerRef.current;
    const content = contentRef.current;
    if (!container || !content) return;

    const measure = () => {
      const next = Math.max(0, Math.ceil(container.scrollWidth - container.clientWidth));
      const clamped = next > 1 ? next : 0;
      setOverflowPx(clamped);
      if (clamped === 0 && container.scrollLeft !== 0) {
        container.scrollLeft = 0;
      }
    };

    measure();

    const observer = new ResizeObserver(measure);
    observer.observe(container);
    observer.observe(content);
    return () => observer.disconnect();
  }, [measureKey]);

  const isOverflowing = overflowPx > 1;

  // Looping marquee state machine driven by real scrollLeft so HeroUI ScrollShadow
  // animates its built-in scroll-driven fades smoothly on both edges:
  // 3s idle -> scroll to end -> 3s end hold -> fade out -> silent reset to 0 -> fade in -> repeat
  useEffect(() => {
    const container = containerRef.current;
    if (!isOverflowing) {
      if (container && container.scrollLeft !== 0) {
        container.scrollLeft = 0;
      }
      setPhase("idle-start");
      return;
    }

    if (phase === "scrolling") {
      if (!container) return;
      const maxScroll = Math.max(0, container.scrollWidth - container.clientWidth);
      if (maxScroll <= 1) {
        setPhase("idle-start");
        return;
      }

      const durationMs = Math.max(
        MIN_SCROLL_DURATION_MS,
        Math.round((maxScroll / SCROLL_SPEED_PX_PER_SEC) * 1000)
      );
      const startTime = performance.now();
      let rafId = 0;

      const tick = (now: number) => {
        const progress = Math.min(1, (now - startTime) / durationMs);
        container.scrollLeft = progress * maxScroll;
        if (progress < 1) {
          rafId = window.requestAnimationFrame(tick);
        } else {
          container.scrollLeft = maxScroll;
          setPhase("idle-end");
        }
      };

      rafId = window.requestAnimationFrame(tick);
      return () => window.cancelAnimationFrame(rafId);
    }

    if (phase === "resetting") {
      if (container) {
        container.scrollLeft = 0;
      }
      let innerRaf = 0;
      const outerRaf = window.requestAnimationFrame(() => {
        innerRaf = window.requestAnimationFrame(() => {
          setPhase("fading-in");
        });
      });
      return () => {
        window.cancelAnimationFrame(outerRaf);
        if (innerRaf) window.cancelAnimationFrame(innerRaf);
      };
    }

    const delay =
      phase === "idle-start"
        ? IDLE_START_MS
        : phase === "idle-end"
          ? END_HOLD_MS
          : FADE_DURATION_MS;

    const nextPhase: MarqueePhase =
      phase === "idle-start"
        ? "scrolling"
        : phase === "idle-end"
          ? "fading-out"
          : phase === "fading-out"
            ? "resetting"
            : "idle-start";

    const timer = window.setTimeout(() => setPhase(nextPhase), delay);
    return () => window.clearTimeout(timer);
  }, [isOverflowing, phase, overflowPx]);

  const opacity = isOverflowing && (phase === "fading-out" || phase === "resetting") ? 0 : 1;
  const transition =
    isOverflowing && (phase === "fading-out" || phase === "fading-in")
      ? `opacity ${FADE_DURATION_MS}ms ease-in-out`
      : "none";

  const contentStyle: CSSProperties = {
    opacity,
    transition,
  };

  return (
    <ScrollShadow
      ref={containerRef}
      hideScrollBar
      className={`w-full overflow-y-hidden ${className}`.trim()}
      orientation="horizontal"
      size={24}
    >
      <span ref={contentRef} className="inline-block whitespace-nowrap" style={contentStyle}>
        {children}
      </span>
    </ScrollShadow>
  );
}
