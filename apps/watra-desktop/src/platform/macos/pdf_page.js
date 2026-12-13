
(() => {
    const signal = globalThis.watraMediaPlayback;
    if (typeof signal !== "function") return;

    if (window === window.top && ["http:", "https:"].includes(location.protocol)) {
        if (document.contentType === "application/pdf") signal("pdf:main");
        return;
    }
    if (location.protocol !== "chrome-extension:" ||
        location.hostname !== "mhjfbmdgcfjbbpaeojofohoefgiehjai" ||
        location.pathname !== "/index.html") return;

    let previous = "pdf:clear";
    function report() {
        // The bundled Chromium viewer exposes its page and count through this control.
        const viewer = document.querySelector("pdf-viewer");
        const toolbar = viewer?.shadowRoot?.querySelector("viewer-toolbar");
        const selector = toolbar?.shadowRoot?.querySelector("viewer-page-selector")?.shadowRoot;
        const page = Number(selector?.querySelector("input")?.value);
        const total = Number(selector?.getElementById("pagelength")?.textContent);
        const next = Number.isSafeInteger(page) && Number.isSafeInteger(total) &&
            page > 0 && page <= total ? `pdf:${page}/${total}` : "pdf:clear";
        if (next !== previous) {
            signal(next);
            previous = next;
        }
    }
    setInterval(report, 500);
    report();
})();
