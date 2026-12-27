// The front rider steers, so their height picks the frame.
export function frameFor(front, back) {
  const size = front < 165 ? "S" : front < 180 ? "M" : "L";
  // More than 30 cm between the riders needs the split frame.
  return Math.abs(front - back) > 30 ? `${size}-split` : size;
}
