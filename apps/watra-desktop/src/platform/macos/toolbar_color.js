
(() => {
    if (window !== window.top || document.contentType !== "text/html" ||
        !["http:", "https:"].includes(location.protocol)) return;
    const signal = globalThis.watraMediaPlayback;
    if (typeof signal !== "function") return;

    // Composite CSS colors only. No page pixels, images or text leave the document.
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const paint = canvas.getContext("2d", {willReadFrequently: true});
    if (!paint) return;
    const observer = new MutationObserver(schedule);
    function sample(x) {
        const layers = [];
        for (let node = document.elementFromPoint(x, 3); node; node = node.parentElement) {
            observer.observe(node, {attributes: true, attributeFilter: ["class", "style", "data-theme"]});
            const style = getComputedStyle(node);
            layers.push(style.backgroundColor);
            if (style.backgroundColor.startsWith("rgb(")) break;
        }
        paint.fillStyle = getComputedStyle(document.documentElement).colorScheme === "dark"
            ? "#121212" : "#ffffff";
        paint.fillRect(0, 0, 1, 1);
        for (const layer of layers.reverse()) {
            paint.fillStyle = layer;
            paint.fillRect(0, 0, 1, 1);
        }
        const [r, g, b] = paint.getImageData(0, 0, 1, 1).data;
        return (r << 16) | (g << 8) | b;
    }

    let pending = false;
    let last = null;
    function update() {
        pending = false;
        if (document.hidden || !document.body || !innerWidth) return;
        observer.disconnect();
        const votes = new Map();
        for (const fraction of [0.5, 0.15, 0.85, 0.32, 0.68]) {
            const color = sample(innerWidth * fraction);
            votes.set(color, (votes.get(color) || 0) + 1);
        }
        for (const node of [document.documentElement, document.body]) {
            observer.observe(node, {attributes: true, childList: true});
        }
        const [color] = [...votes].sort((a, b) => b[1] - a[1])[0];
        if (color !== last) {
            signal("toolbar:" + color.toString(16).padStart(6, "0"));
            last = color;
        }
    }
    function schedule() {
        if (!pending && !document.hidden) {
            pending = true;
            setTimeout(update, 120);
        }
    }
    for (const name of ["load", "pageshow", "resize", "scroll", "visibilitychange"]) {
        addEventListener(name, schedule, {passive: true});
    }
    matchMedia("(prefers-color-scheme: dark)").addEventListener("change", schedule);
    globalThis.navigation?.addEventListener("navigatesuccess", schedule);
    if (document.readyState === "loading") {
        addEventListener("DOMContentLoaded", update, {once: true});
    } else {
        update();
    }
})();
