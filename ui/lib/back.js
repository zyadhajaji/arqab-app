// The Back button closes what lies open over a page before it leaves the page. A sheet does this itself (lib/ui.js); this is for a
// panel that is part of its page, like the one of the Brain. One open panel is one step in the history.
let open = null, hushed = "";
// `close` runs when the owner goes back. `under` is the address of the page without the panel.
export function layer(under, close) {
  if (!history.state?.layer) { if (location.hash !== under) history.replaceState(history.state, "", under); history.pushState({ layer: true, under }, ""); }
  open = { under: history.state.under, close };
}
// Closing by hand is going back too, so no dead step stays behind. False: nothing was open.
export function unlayer() { if (!open) return false; history.back(); return true; }
addEventListener("popstate", () => {
  if (!open) return;
  const { under, close } = open; open = null;
  if (location.hash !== under) return; // a link inside it was followed: that is a new page
  hushed = location.href; setTimeout(() => { hushed = ""; }, 300);
  close();
});
// The address changed only because a panel closed: the page that is showing is the right one.
export const onlyClosed = (url) => !!hushed && url === hushed;
