// Day and night walls. Runs before first paint (plain script, not a module).
// Night is how Arqab looks. The button switches to day, and the choice stays.
(function () {
  var root = document.documentElement;
  function saved() { try { return localStorage.getItem("arqab_theme"); } catch (e) { return null; } }
  function apply(quiet) {
    var t = saved() || "night";
    if (root.dataset.theme === t) return;
    root.dataset.theme = t;
    var m = document.querySelector('meta[name="theme-color"]');
    if (m) m.content = t === "night" ? "#0d0c0e" : "#ddd9da";
    if (!quiet) document.dispatchEvent(new CustomEvent("arqab:theme", { detail: t }));
  }
  window.arqabTheme = {
    get: function () { return root.dataset.theme; },
    toggle: function () {
      var next = root.dataset.theme === "night" ? "day" : "night";
      try { if (next === "night") localStorage.removeItem("arqab_theme"); else localStorage.setItem("arqab_theme", next); } catch (e) { root.dataset.theme = next; }
      apply();
      return next;
    },
  };
  // Motion follows Windows ("animation effects") until you choose for Arqab itself.
  var still = matchMedia("(prefers-reduced-motion: reduce)");
  function system() { return still.matches ? "off" : "on"; }
  function move() { var c = null; try { c = localStorage.getItem("arqab_motion"); } catch (e) {} root.dataset.motion = c || system(); document.dispatchEvent(new CustomEvent("arqab:motion")); }
  window.arqabMotion = {
    get: function () { return root.dataset.motion; },
    toggle: function () {
      var next = root.dataset.motion === "on" ? "off" : "on";
      try { if (next === system()) localStorage.removeItem("arqab_motion"); else localStorage.setItem("arqab_motion", next); } catch (e) {}
      root.dataset.motion = next;
      document.dispatchEvent(new CustomEvent("arqab:motion"));
    },
  };
  still.addEventListener("change", move);
  move();
  apply(true);
})();
// The brain on Home stands right under the words. How tall they were last time (views/today.js) is known before they are here,
// so it does not have to move when they come.
try { var tall = localStorage.getItem(innerWidth > 860 ? "arqab_words_d" : "arqab_words_m"); if (+tall) document.documentElement.style.setProperty("--word-h", +tall + "px"); } catch (e) {}
// Opening on Home: its room and the still of the brain are there before anything else has loaded.
if (/^(#\/?)?$/.test(location.hash)) { document.documentElement.setAttribute("data-first", ""); document.documentElement.setAttribute("data-room", ""); var pic = document.createElement("link"); pic.rel = "preload"; pic.as = "image"; pic.href = "/assets/mind/still" + (document.documentElement.dataset.theme === "day" ? "-day" : "") + ".webp"; document.head.appendChild(pic); }
