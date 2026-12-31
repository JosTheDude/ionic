/** Bit masks for one hour: 360 ten-second slices, least significant bit first. */

export const SLICES_PER_HOUR = 360;
export const MASK_BYTES = 45;

export type Mask = Uint8Array;

const BITS = Uint8Array.from({ length: 256 }, (_, n) => {
  let count = 0;
  for (let v = n; v; v >>= 1) count += v & 1;
  return count;
});

export const emptyMask = (): Mask => new Uint8Array(MASK_BYTES);

export function popcount(mask: Mask): number {
  let total = 0;
  for (const byte of mask) total += BITS[byte]!;
  return total;
}

export const hasBit = (mask: Mask, i: number): boolean => ((mask[i >> 3] ?? 0) & (1 << (i & 7))) !== 0;

export function setBit(mask: Mask, i: number): void {
  mask[i >> 3]! |= 1 << (i & 7);
}

/** `target |= source`. A zero-length source is an empty mask. */
export function orInto(target: Mask, source: Mask): void {
  for (let i = 0; i < source.length; i++) target[i]! |= source[i]!;
}

/** Strict: exactly 45 bytes in standard base64, which is always 60 characters. */
export function decodeMask(text: unknown): Mask | null {
  if (typeof text !== "string" || !/^[A-Za-z0-9+/]{60}$/.test(text)) return null;
  return new Uint8Array(Buffer.from(text, "base64"));
}

export function encodeMask(mask: Mask): string {
  const full = emptyMask();
  orInto(full, mask);
  return Buffer.from(full).toString("base64");
}
