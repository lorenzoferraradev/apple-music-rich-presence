import { useEffect, useMemo, useState, type CSSProperties } from "react";
import type { ThemeMode } from "../bridge";
import {
  adaptPaletteForTheme,
  extractCoverPalette,
  type HslColor,
} from "../utils/coverPalette";

interface LiquidBackdropProps {
  artworkUrl: string | null;
  theme: ThemeMode;
}

export function LiquidBackdrop({ artworkUrl, theme }: LiquidBackdropProps) {
  const [palette, setPalette] = useState<HslColor[] | null>(null);

  useEffect(() => {
    if (!artworkUrl) {
      setPalette(null);
      return;
    }

    let cancelled = false;
    extractCoverPalette(artworkUrl)
      .then((nextPalette) => {
        if (!cancelled) {
          setPalette(nextPalette);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setPalette(null);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [artworkUrl]);

  const colors = useMemo(
    () => (palette ? adaptPaletteForTheme(palette, theme) : null),
    [palette, theme]
  );

  const meshStyle: CSSProperties = colors
    ? ({
        "--liquid-c1": colors[0],
        "--liquid-c2": colors[1],
        "--liquid-c3": colors[2],
        "--liquid-c4": colors[3],
        opacity: 1,
      } as CSSProperties)
    : { opacity: 0 };

  return (
    <div
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 overflow-hidden rounded-[28px]"
    >
      <div className="liquid-mesh absolute inset-0" style={meshStyle}>
        <div className="liquid-blob liquid-blob-1" />
        <div className="liquid-blob liquid-blob-2" />
        <div className="liquid-blob liquid-blob-3" />
        <div className="liquid-blob liquid-blob-4" />
      </div>
      <div className="liquid-veil absolute inset-0" />
    </div>
  );
}
