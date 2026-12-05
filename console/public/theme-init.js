(function () {
    var theme = "dark";
    try {
        if (window.localStorage.getItem("poph-console.theme") === "light") {
            theme = "light";
        }
    } catch {
        theme = "dark";
    }
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.style.colorScheme = theme;
})();
