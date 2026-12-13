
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

    function pageSelector() {
        // The bundled Chromium viewer exposes its page and count through this control.
        const viewer = document.querySelector("pdf-viewer");
        const toolbar = viewer?.shadowRoot?.querySelector("viewer-toolbar");
        return toolbar?.shadowRoot?.querySelector("viewer-page-selector")?.shadowRoot;
    }

    function readPage() {
        const selector = pageSelector();
        const input = selector?.querySelector("input");
        const page = Number(input?.value);
        const total = Number(selector?.getElementById("pagelength")?.textContent);
        return {selector, input, page, total};
    }

    let previous = "pdf:clear";
    function report() {
        const {selector, input, page, total} = readPage();
        if (input && selector.activeElement === input) return;
        const next = Number.isSafeInteger(page) && Number.isSafeInteger(total) &&
            page > 0 && page <= total ? `pdf:${page}/${total}` : "pdf:clear";
        if (next !== previous) {
            signal(next);
            previous = next;
        }
    }

    globalThis.watraStepPdfPage = step => {
        if (step !== -1 && step !== 1) return;
        const {selector, input, page, total} = readPage();
        if (!input || selector.activeElement === input ||
            !Number.isSafeInteger(page) || !Number.isSafeInteger(total) ||
            page < 1 || page > total || page + step < 1 || page + step > total) return;

        input.value = String(page + step);
        input.dispatchEvent(new Event("change", {bubbles: true}));
    };

    setInterval(report, 500);
    report();
})();
