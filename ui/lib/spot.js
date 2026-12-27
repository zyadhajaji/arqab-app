// Where a message can stand without lying on anything you can press. Plain numbers, so node can test it.
// `h` is its height, `low` the lowest place its bottom may be, `top` the highest its top may be, `boxes` the [top, bottom] of what it
// would cover. The bottom first, then under the header, then the free gap nearest to the bottom; null when there is none at all.
export function freeSpot({ h, low, top, boxes, air = 6 }) {
  const free = (y) => y >= top && boxes.every(([a, b]) => y + h + air <= a || y - air >= b);
  if (free(low - h)) return low - h;
  if (free(top)) return top;
  // A gap always starts where something ends: only those places are worth trying.
  return boxes.map(([a]) => a - h - air).filter((y) => y <= low - h && free(y)).sort((a, b) => b - a)[0] ?? null;
}
