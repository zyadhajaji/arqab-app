// 24 labels on one sheet: 3 across, 8 down.
export const PER_SHEET = 24;
export const sheets = (labels) => Math.ceil(labels / PER_SHEET);
