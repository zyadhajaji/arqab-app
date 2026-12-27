// The room the Mind stands in: one even wall behind the page, dark at night and bright by day, so the edge of its picture is
// never seen. Nothing to import: the router needs it first.
const page = document.documentElement;
export function room(on = page.hasAttribute("data-room")) { page.toggleAttribute("data-room", on); }
