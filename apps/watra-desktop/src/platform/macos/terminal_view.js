(expectedUrl, mode, label) => {
    if (location.href !== expectedUrl || window.top !== window) return null;

    const previous = globalThis.watraTerminalView;
    if (previous?.host.isConnected && previous.dialog.open && previous.mode === mode) return mode;
    const previousScroll = previous?.dialog.scrollTop ?? 0;
    previous?.dispose();
    if (!mode) return "off";
    if (!document.body || document.contentType !== "text/html") return null;

    const host = document.createElement("div");
    const shadow = host.attachShadow({ mode: "closed" });
    const theme = new CSSStyleSheet();
    theme.replaceSync(`
        dialog {
            all: initial;
            position: fixed;
            inset: 0;
            box-sizing: border-box;
            inline-size: 100%;
            block-size: 100%;
            max-inline-size: none;
            max-block-size: none;
            margin: 0;
            padding: clamp(1.2rem, 5vw, 4rem);
            border: 0;
            overflow: auto;
            color: #f0bf72;
            background: #171410;
            color-scheme: dark;
            font: 1rem/1.65 ui-monospace, Menlo, monospace;
            overflow-wrap: anywhere;
        }
        dialog::backdrop { background: #171410; }
        main { max-inline-size: 78ch; margin-inline: auto; }
        h1, h2, h3, h4, h5, h6 { color: #ffd794; line-height: 1.3; }
        a { color: #ffda9e; text-decoration: underline; text-underline-offset: .22em; }
        a:focus-visible { outline: 2px solid #ffd794; outline-offset: .2em; }
        pre { overflow: auto; padding: 1rem; background: #242019; }
        pre.image { font-size: clamp(.52rem, 1.55vw, .875rem); line-height: 1.1; }
        figure { margin-inline: 0; }
        figcaption { color: #d7ad70; }
        blockquote { margin-inline: 0; padding-inline-start: 1rem; border-inline-start: 2px solid; }
        table { display: block; overflow: auto; border-collapse: collapse; }
        th, td { padding: .3rem .6rem; border: 1px solid #78613e; }
    `);
    shadow.adoptedStyleSheets = [theme];

    const dialog = document.createElement("dialog");
    dialog.setAttribute("aria-label", label);
    dialog.addEventListener("cancel", event => event.preventDefault());
    const output = document.createElement("main");
    dialog.append(output);
    shadow.append(dialog);
    const images = [];
    const anchors = new Map();
    const savedLinks = [];
    const tags = new Set("H1 H2 H3 H4 H5 H6 P UL OL LI DL DT DD PRE CODE BLOCKQUOTE STRONG B EM I S U SUP SUB BR HR TABLE CAPTION THEAD TBODY TFOOT TR TH TD FIGURE FIGCAPTION A".split(" "));
    const omit = new Set("SCRIPT STYLE TEMPLATE NOSCRIPT IFRAME EMBED OBJECT SVG CANVAS AUDIO VIDEO FORM INPUT BUTTON SELECT TEXTAREA".split(" "));
    const blocks = new Set("ADDRESS ARTICLE ASIDE DIV FOOTER HEADER MAIN NAV SECTION".split(" "));
    const source = document.querySelector("main, [role=main]") ?? document.querySelector("article") ?? document.body;
    let nodesLeft = 24000;
    let textLeft = 750000;

    function copy(source, parent, depth) {
        if (depth > 72 || nodesLeft-- <= 0 || textLeft <= 0) return;
        if (source.nodeType === Node.TEXT_NODE) {
            const text = source.data.slice(0, textLeft);
            textLeft -= text.length;
            parent.append(document.createTextNode(text));
            return;
        }
        if (source.nodeType !== Node.ELEMENT_NODE || omit.has(source.tagName) ||
            source.hidden || source.getAttribute("aria-hidden") === "true") return;
        const style = getComputedStyle(source);
        if (style.display === "none" || style.visibility === "hidden" || style.visibility === "collapse") return;

        if (source.tagName === "IMG") {
            const alt = (source.getAttribute("alt") ?? "").trim().slice(0, 1000);
            if (mode === "ascii" && images.length < 32) {
                const figure = document.createElement("figure");
                const art = document.createElement("pre");
                art.className = "image";
                art.hidden = true;
                art.setAttribute("aria-hidden", "true");
                figure.append(art);
                if (alt) {
                    const caption = document.createElement("figcaption");
                    caption.textContent = alt;
                    figure.append(caption);
                }
                parent.append(figure);
                images.push({ source, art, figure, alt });
            } else if (alt) {
                const caption = document.createElement("span");
                caption.textContent = alt;
                parent.append(caption);
            }
            return;
        }

        const name = source.tagName;
        const tag = tags.has(name) ? name.toLowerCase() : blocks.has(name) || source.id ? "div" : null;
        const cloned = tag ? document.createElement(tag) : null;
        if (cloned) {
            if (source.id && !anchors.has(source.id)) anchors.set(source.id, cloned);
            if (name === "A") {
                try {
                    const href = source.getAttribute("href");
                    const target = href === null ? null : new URL(href, document.baseURI);
                    if (target && ["http:", "https:"].includes(target.protocol)) {
                        cloned.href = target.href;
                        savedLinks.push([cloned, target]);
                    }
                } catch {
                    // A broken link still contributes its text.
                }
            }
            parent.append(cloned);
        }
        for (const child of source.childNodes) {
            if (nodesLeft <= 0 || textLeft <= 0) break;
            copy(child, cloned ?? parent, depth + 1);
        }
    }

    copy(source, output, 0);

    const currentPage = new URL(location.href);
    currentPage.hash = "";
    for (const [link, target] of savedLinks) {
        if (!target.hash || !target.href.startsWith(currentPage.href + "#")) continue;
        let destination;
        try {
            destination = anchors.get(decodeURIComponent(target.hash.slice(1)));
        } catch {
            continue;
        }
        if (destination) {
            link.addEventListener("click", event => {
                if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return;
                event.preventDefault();
                destination.scrollIntoView();
            });
        }
    }

    if (!output.textContent.trim() && !images.length) return null;
    const observer = new IntersectionObserver(entries => {
        for (const entry of entries) {
            if (!entry.isIntersecting) continue;
            observer.unobserve(entry.target);
            const image = images.find(image => image.figure === entry.target);
            if (!image) continue;
            const art = imageToAscii(image.source);
            if (art) {
                image.art.textContent = art;
                image.art.hidden = false;
            } else if (!image.alt) {
                image.figure.remove();
            }
        }
    }, { root: dialog, rootMargin: "200px" });

    document.documentElement.append(host);
    try {
        dialog.showModal();
    } catch {
        observer.disconnect();
        host.remove();
        return null;
    }
    dialog.scrollTop = previousScroll;
    for (const image of images) observer.observe(image.figure);

    globalThis.watraTerminalView = { host, dialog, mode, dispose() {
        observer.disconnect();
        if (dialog.open) dialog.close();
        host.remove();
        delete globalThis.watraTerminalView;
    } };
    return mode;

    function imageToAscii(image) {
        if (!image.complete || !image.naturalWidth || !image.naturalHeight) return null;
        const ratio = image.naturalHeight / image.naturalWidth * 0.48;
        const columns = Math.max(1, Math.min(64, Math.floor(28 / ratio)));
        const rows = Math.max(1, Math.min(28, Math.round(columns * ratio)));
        const canvas = document.createElement("canvas");
        canvas.width = columns;
        canvas.height = rows;
        const context = canvas.getContext("2d");
        if (!context) return null;
        try {
            context.drawImage(image, 0, 0, columns, rows);
            const data = context.getImageData(0, 0, columns, rows).data;
            const ramp = " .:-=+*#%@";
            const result = [];
            for (let y = 0; y < rows; y++) {
                let line = "";
                for (let x = 0; x < columns; x++) {
                    const i = (y * columns + x) * 4;
                    const luminance = (0.2126 * data[i] + 0.7152 * data[i + 1] + 0.0722 * data[i + 2]) * data[i + 3] / 65025;
                    line += ramp[Math.round(luminance * (ramp.length - 1))];
                }
                result.push(line);
            }
            return result.join("\n");
        } catch {
            // Tainted or unreadable image data falls back to its caption.
            return null;
        }
    }
}
