// One list per oven, longest bake first.
export const perOven = (orders, oven) =>
  orders.filter((o) => o.oven === oven).sort((a, b) => b.minutes - a.minutes);
