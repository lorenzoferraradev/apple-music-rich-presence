export type HslColor = [number, number, number];
export type LiquidColors = [string, string, string, string];

const MAX_CACHE_ENTRIES = 40;
const SAMPLE_SIZE = 32;
const paletteCache = new Map<string, HslColor[]>();

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function rgbToHsl(r: number, g: number, b: number): HslColor {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const delta = max - min;
  const l = (max + min) / 2;

  let h = 0;
  let s = 0;

  if (delta > 0.0001) {
    s = l > 0.5 ? delta / (2 - max - min) : delta / (max + min);
    switch (max) {
      case rn:
        h = ((gn - bn) / delta + (gn < bn ? 6 : 0)) / 6;
        break;
      case gn:
        h = ((bn - rn) / delta + 2) / 6;
        break;
      default:
        h = ((rn - gn) / delta + 4) / 6;
        break;
    }
  }

  return [Math.round(h * 360), Math.round(s * 100), Math.round(l * 100)];
}

function hslToCss([h, s, l]: HslColor): string {
  return `hsl(${Math.round(((h % 360) + 360) % 360)} ${Math.round(s)}% ${Math.round(l)}%)`;
}

function colorDistanceSq(a: [number, number, number], b: [number, number, number]): number {
  const dr = a[0] - b[0];
  const dg = a[1] - b[1];
  const db = a[2] - b[2];
  return dr * dr + dg * dg + db * db;
}

interface ColorBucket {
  weight: number;
  rSum: number;
  gSum: number;
  bSum: number;
}

function extractFromImage(img: HTMLImageElement): HslColor[] {
  const canvas = document.createElement("canvas");
  canvas.width = SAMPLE_SIZE;
  canvas.height = SAMPLE_SIZE;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) {
    return [
      [0, 0, 35],
      [0, 0, 42],
      [0, 0, 30],
      [0, 0, 48],
    ];
  }

  ctx.drawImage(img, 0, 0, SAMPLE_SIZE, SAMPLE_SIZE);
  const { data } = ctx.getImageData(0, 0, SAMPLE_SIZE, SAMPLE_SIZE);

  const buckets = new Map<number, ColorBucket>();

  for (let i = 0; i < data.length; i += 4) {
    const a = data[i + 3];
    if (a < 180) continue;

    const r = data[i];
    const g = data[i + 1];
    const b = data[i + 2];
    const [, sat, light] = rgbToHsl(r, g, b);

    // Favor richer chromatic pixels while keeping monochrome covers represented.
    let weight = 1 + (sat / 100) * 2.5;
    if (light < 8 || light > 94) {
      weight *= 0.25;
    }

    const key = ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4);
    const bucket = buckets.get(key);
    if (bucket) {
      bucket.weight += weight;
      bucket.rSum += r * weight;
      bucket.gSum += g * weight;
      bucket.bSum += b * weight;
    } else {
      buckets.set(key, {
        weight,
        rSum: r * weight,
        gSum: g * weight,
        bSum: b * weight,
      });
    }
  }

  const sorted = Array.from(buckets.values()).sort((a, b) => b.weight - a.weight);
  const chosenRgb: [number, number, number][] = [];

  const pickWithThreshold = (minDistSq: number) => {
    for (const bucket of sorted) {
      if (chosenRgb.length >= 4) break;
      const rgb: [number, number, number] = [
        bucket.rSum / bucket.weight,
        bucket.gSum / bucket.weight,
        bucket.bSum / bucket.weight,
      ];
      if (chosenRgb.every((existing) => colorDistanceSq(existing, rgb) >= minDistSq)) {
        chosenRgb.push(rgb);
      }
    }
  };

  pickWithThreshold(52 * 52);
  if (chosenRgb.length < 4) {
    pickWithThreshold(28 * 28);
  }

  const palette = chosenRgb.map(([r, g, b]) => rgbToHsl(r, g, b));

  if (palette.length === 0) {
    return [
      [0, 0, 35],
      [0, 0, 42],
      [0, 0, 30],
      [0, 0, 48],
    ];
  }

  // Derive harmonious tonal/hue-shifted complements if the cover has fewer than 4 distinct colors.
  const base = palette[0];
  const variations: HslColor[] = [
    [(base[0] + 28) % 360, base[1], clamp(base[2] + 10, 18, 82)],
    [(base[0] + 332) % 360, base[1], clamp(base[2] - 8, 16, 78)],
    [(base[0] + 18) % 360, clamp(base[1] * 0.85, 0, 100), clamp(base[2] + 16, 20, 86)],
  ];
  let varIndex = 0;
  while (palette.length < 4) {
    palette.push(variations[varIndex % variations.length]);
    varIndex += 1;
  }

  return palette.slice(0, 4);
}

export async function extractCoverPalette(artworkUrl: string): Promise<HslColor[]> {
  const cached = paletteCache.get(artworkUrl);
  if (cached) {
    return cached;
  }

  const thumbUrl = `http://amrp.localhost/cover-thumb?url=${encodeURIComponent(artworkUrl)}`;
  const palette = await new Promise<HslColor[]>((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      try {
        resolve(extractFromImage(img));
      } catch (err) {
        reject(err);
      }
    };
    img.onerror = () => reject(new Error("Failed to load cover thumbnail"));
    img.src = thumbUrl;
  });

  if (paletteCache.size >= MAX_CACHE_ENTRIES) {
    const oldestKey = paletteCache.keys().next().value;
    if (oldestKey) {
      paletteCache.delete(oldestKey);
    }
  }
  paletteCache.set(artworkUrl, palette);
  return palette;
}

export function adaptPaletteForTheme(
  palette: HslColor[],
  theme: "dark" | "light"
): LiquidColors {
  const adapted = palette.slice(0, 4).map(([h, s, l]): string => {
    const isMono = s < 8;
    if (theme === "dark") {
      if (isMono) {
        return hslToCss([h, clamp(s, 0, 6), clamp(l, 26, 48)]);
      }
      return hslToCss([h, clamp(s, 42, 82), clamp(l, 34, 56)]);
    }

    if (isMono) {
      return hslToCss([h, clamp(s, 0, 6), clamp(l, 68, 82)]);
    }
    return hslToCss([h, clamp(s, 38, 72), clamp(l, 58, 76)]);
  });

  while (adapted.length < 4) {
    adapted.push(adapted[0] ?? (theme === "dark" ? "#3e3e3e" : "#efeae0"));
  }

  return [adapted[0], adapted[1], adapted[2], adapted[3]];
}
