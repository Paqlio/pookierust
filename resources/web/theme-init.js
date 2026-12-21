(function () {
  try {
    var mode = localStorage.getItem("pookie.theme") || "system";
    var dark = mode === "dark" || (mode === "system"
      && window.matchMedia("(prefers-color-scheme: dark)").matches);
    var theme = dark ? "dark" : "light";
    document.documentElement.dataset.theme = "pookie-" + theme;
    document.documentElement.style.colorScheme = theme;
    var meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.setAttribute("content", dark ? "#101119" : "#F7F8FC");
  } catch (error) {
    document.documentElement.dataset.theme = "pookie-dark";
  }
})();
