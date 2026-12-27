// The picture beside the sign-in: cells at rest, one in each colour. It says nothing about what is inside.
import { pack, tissue } from "./cells.js";

const box = document.querySelector(".scene"), COLOURS = ["blue", "red", "violet", "teal", "ochre", "pink", "green", "red", "blue", "violet", "teal"];
if (box) {
  const size = () => (box.clientWidth < 700 ? { min: 110, most: 4, high: box.clientHeight / 3, low: 60 } : { min: 170, most: 3, high: box.clientHeight / 4, low: 120 });
  box.append(...COLOURS.slice(0, box.clientWidth < 700 ? 7 : 11).map(() => document.createElement("div")));
  [...box.children].forEach((el, i) => tissue(el, { area: `var(--t-${COLOURS[i]})`, seed: `door${i}`, lit: [0.9, 0.5, 0.75, 0.4][i % 4] }));
  pack(box, size());
}
