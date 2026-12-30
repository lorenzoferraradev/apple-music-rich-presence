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
  | "pre-scroll-fade"
  | "scrolling"
  | "idle-end"
  | "fading-out"
  | "resetting"
  | "fading-in";

const IDLE_BEFORE_LEFT_FADE_MS = 2000;
const LEFT_FADE_IN_MS = 1000;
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
  // 2s idle -> 1s left-fade-in (3s total start wait) -> scroll to end
  // -> 3s end hold -> fade out -> silent reset to 0 -> fade in -> repeat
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
        ? IDLE_BEFORE_LEFT_FADE_MS
        : phase === "pre-scroll-fade"
          ? LEFT_FADE_IN_MS
          : phase === "scrolling"
            ? scrollDurationMs
            : phase === "idle-end"
              ? END_HOLD_MS
              : FADE_DURATION_MS;

    const nextPhase: MarqueePhase =
      phase === "idle-start"
        ? "pre-scroll-fade"
        : phase === "pre-scroll-fade"
          ? "scrolling"
          : phase === "scrolling"
            ? "idle-end"
            : phase === "idle-end"
              ? "fading-out"
              : phase === "fading-out"
                ? "resetting"
                : "idle-start";

    const timer = window.setTimeout(() => setPhase(nextPhase), delay);
    return () => window.clearTimeout(timer);
  }, [isOverflowing, phase, scrollDurationMs]);

  const leftStop =
    phase === "pre-scroll-fade" ||
    phase === "scrolling" ||
    phase === "idle-end" ||
    phase === "fading-out"
      ? "16px"
      : "0px";

  const rightStop = phase === "idle-end" || phase === "fading-out" ? "0px" : "24px";

  const containerStyle: CSSProperties | undefined = isOverflowing
    ? ({
        "--marquee-left-stop": leftStop,
        "--marquee-right-stop": rightStop,
      } as CSSProperties)
    : undefined;

  const containerClassName = [
    "relative w-full overflow-hidden",
    isOverflowing ? "marquee-mask" : "",
    isOverflowing && phase === "resetting" ? "marquee-mask--instant" : "",
    className,
  ]
    .filter(Boolean)
    .join(" ");

  const translateX =
    isOverflowing &&
    (phase === "scrolling" || phase === "idle-end" || phase === "fading-out")
      ? -overflowPx
      : 0;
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
    <div ref={containerRef} className={containerClassName} style={containerStyle}>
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
