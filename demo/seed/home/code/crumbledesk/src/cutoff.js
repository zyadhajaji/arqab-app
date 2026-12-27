// Orders after the cut-off hour count for the day after tomorrow.
export const DEFAULT_CUTOFF = 16;

export function bakingDay(orderedAt, cutoffHour = DEFAULT_CUTOFF) {
  const day = new Date(orderedAt);
  day.setDate(day.getDate() + (day.getHours() >= cutoffHour ? 2 : 1));
  return day.toISOString().slice(0, 10);
}
