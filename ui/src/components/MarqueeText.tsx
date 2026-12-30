import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";

type MarqueePhase = "idle-start" | "scrolling" | "fading-out" | "resetting" | "fading-in";

const START_DELAY_MS = 1000;
const END_SETTLE_MS = 250;
const FADE_DURATION_MS = 650;
const SCROLL_SPEED_PX_PER_SEC = 28;
const MIN_SCROLL_DURATION_MS = 2400;

const MASK_RIGHT_FADE =
  "linear-gradient(to right, #000 0%, #000 calc(100% - 24px), transparent 100%)";
const MASK_BOTH_FADE =
  "linear-gradient(to right, transparent 0%, #000 16px, #000 calc(100% - 24px), transparent 100%)";
const MASK_LEFT_FADE = "linear-gradient(to right, transparent 0%, #000 16px, #000 100%)";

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
    setPhase("idle-start");
  }, [measureKey]);

  // Measure horizontal overflow and react to layout/font changes.
  useLayoutEffect(() => {
    const container = containerRef.current;
    const content = contentRef.current;
    if (!container || !content) return;

    const measure = () => {
      const next = Math.max(0, Math.ceil(content.scrollWidth - container.clientWidth));
      setOverflowPx(next > 1 ? next : 0);
    };

    measure();

    const observer = new ResizeObserver(measure);
    observer.observe(container);
    observer.observe(content);
    return () => observer.disconnect();
  }, [measureKey]);

  const isOverflowing = overflowPx > 1;
  const scrollDurationMs = Math.max(
    MIN_SCROLL_DURATION_MS,
    Math.round((overflowPx / SCROLL_SPEED_PX_PER_SEC) * 1000)
  );

  // Looping marquee state machine:
  // wait 1s -> scroll to end -> fade out -> silent reset to 0 -> fade in -> repeat
  useEffect(() => {
    if (!isOverflowing) {
      setPhase("idle-start");
      return;
    }

    if (phase === "resetting") {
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
        ? START_DELAY_MS
        : phase === "scrolling"
          ? scrollDurationMs + END_SETTLE_MS
          : FADE_DURATION_MS;

    const nextPhase: MarqueePhase =
      phase === "idle-start"
        ? "scrolling"
        : phase === "scrolling"
          ? "fading-out"
          : phase === "fading-out"
            ? "resetting"
            : "idle-start";

    const timer = window.setTimeout(() => setPhase(nextPhase), delay);
    return () => window.clearTimeout(timer);
  }, [isOverflowing, phase, scrollDurationMs]);

  const maskImage = !isOverflowing
    ? undefined
    : phase === "scrolling"
      ? MASK_BOTH_FADE
      : phase === "fading-out"
        ? MASK_LEFT_FADE
        : MASK_RIGHT_FADE;

  const containerStyle: CSSProperties | undefined = maskImage
    ? {
        maskImage,
        WebkitMaskImage: maskImage,
      }
    : undefined;

  const translateX =
    isOverflowing && (phase === "scrolling" || phase === "fading-out") ? -overflowPx : 0;
  const opacity = isOverflowing && (phase === "fading-out" || phase === "resetting") ? 0 : 1;
  const transition = !isOverflowing
    ? "none"
    : phase === "scrolling"
      ? `transform ${scrollDurationMs}ms linear`
      : phase === "fading-out" || phase === "fading-in"
        ? `opacity ${FADE_DURATION_MS}ms ease-in-out`
        : "none";

  const contentStyle: CSSProperties = {
    transform: `translate3d(${translateX}px, 0, 0)`,
    opacity,
    transition,
  };

  return (
    <div ref={containerRef} className={`relative w-full overflow-hidden ${className}`} style={containerStyle}>
      <span
        ref={contentRef}
        className="inline-block whitespace-nowrap will-change-transform"
        style={contentStyle}
      >
        {children}
      </span>
    </div>
  );
}
