export const PLACES = 12;

// Whoever waits longest gets the free place.
export const nextInLine = (waiting) =>
  [...waiting].sort((a, b) => a.since - b.since)[0] ?? null;
