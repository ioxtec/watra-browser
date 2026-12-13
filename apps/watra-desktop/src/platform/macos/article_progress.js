
(() => {
    if (window !== window.top || document.contentType !== "text/html" ||
        !["http:", "https:"].includes(location.protocol)) return;
    const signal = globalThis.watraMediaPlayback;
    if (typeof signal !== "function") return;

    let article = null;
    let source = "";
    let readingStarted = false;
    let published = null;
    let timer = null;
    const resize = new ResizeObserver(schedule);

    function update() {
        timer = null;
        if (article && !article.isConnected) findArticle();
        const box = article?.getBoundingClientRect();
        const extent = box ? box.height - innerHeight : 0;
        let progress = null;
        if (box && innerHeight > 0 && extent >= innerHeight) {
            const fraction = Math.max(0, Math.min(1, -box.top / extent));
            readingStarted ||= fraction > 0;
            if (readingStarted) progress = Math.round(fraction * 100);
        }
        if (progress === published) return;
        signal(progress === null ? "reading:clear" : `reading:${progress}`);
        published = progress;
    }

    function schedule() {
        if (timer === null) timer = setTimeout(update, 250);
    }

    function findArticle() {
        const resource = location.origin + location.pathname + location.search;
        const candidates = document.querySelectorAll("article");
        const next = candidates.length === 1 ? candidates[0] : null;
        if (source !== resource || next !== article) {
            resize.disconnect();
            source = resource;
            article = next;
            readingStarted = false;
            if (article) resize.observe(article);
        }
        schedule();
    }

    addEventListener("scroll", () => {
        if (article) schedule();
    }, {passive: true});
    addEventListener("resize", () => { if (article) schedule(); });
    addEventListener("pageshow", findArticle);
    globalThis.navigation?.addEventListener("navigatesuccess", findArticle);
    if (document.readyState === "loading") {
        addEventListener("DOMContentLoaded", findArticle, {once: true});
    } else {
        findArticle();
    }
})();
