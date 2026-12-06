() => {
    const theme = new CSSStyleSheet();
    theme.replaceSync(`
        :root {
            background: #100b06 !important;
            color-scheme: dark !important;
        }
        :root :where(*) {
            color: #ffcd84 !important;
            background-color: transparent !important;
            background-image: none !important;
            font-family: ui-monospace, Menlo, Monaco, Consolas, monospace !important;
            text-shadow: 0 0 .28em #f79b4538 !important;
        }
        :root :where(a, a *) { color: #ffdf9e !important; }
        :root :where(a[href]) { text-decoration: underline !important; }
        :root :where(button, input, select, textarea) {
            background-color: #24170c !important;
            border-color: #7d5429 !important;
        }
        :root :where(img) { opacity: 0 !important; }
        :root :where(svg, canvas, video, iframe) { filter: grayscale(1) sepia(1) !important; }
    `);

    const host = document.createElement("div");
    const layer = host.attachShadow({ mode: "closed" });
    const overlay = new CSSStyleSheet();
    overlay.replaceSync(`
        :host {
            all: initial !important;
            display: block !important;
            position: fixed !important;
            inset: 0 !important;
            z-index: 2147483647 !important;
            pointer-events: none !important;
            overflow: hidden !important;
        }
        :host::after {
            content: "";
            position: absolute;
            inset: 0;
            background:
                repeating-linear-gradient(0deg, #0002 0 1px, transparent 1px 4px),
                radial-gradient(ellipse at center, transparent 48%, #0803004d 100%);
        }
        pre {
            position: absolute;
            box-sizing: border-box;
            display: grid;
            place-items: center;
            overflow: hidden;
            margin: 0;
            color: #ffbd67;
            text-shadow: 0 0 .3em #ff9a4a50;
            background: #171007;
            white-space: pre;
            font: 10px/1.12 ui-monospace, Menlo, Monaco, Consolas, monospace;
        }
        pre.fallback {
            white-space: pre-wrap;
            overflow-wrap: anywhere;
            font-size: 11px;
            padding: .3em;
        }
    `);
    layer.adoptedStyleSheets = [overlay];
    host.setAttribute("aria-hidden", "true");
    document.documentElement.append(host);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, theme];

    const MAX_OBSERVED_IMAGES = 2048;
    const MAX_VISIBLE_IMAGES = 64;
    const watched = new Set();
    const visible = new Set();
    const entries = new Map();
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d", { willReadFrequently: true });
    let pending = 0;

    function schedule() {
        if (!pending) pending = requestAnimationFrame(draw);
    }

    const resize = new ResizeObserver(schedule);
    const intersection = new IntersectionObserver(records => {
        for (const { target, isIntersecting } of records) {
            if (!watched.has(target)) continue;
            if (isIntersecting) {
                visible.add(target);
                resize.observe(target);
            } else {
                visible.delete(target);
                resize.unobserve(target);
            }
        }
        schedule();
    });

    function visit(node, callback) {
        if (node.nodeType !== Node.ELEMENT_NODE) return;
        if (node instanceof HTMLImageElement) callback(node);
        for (const image of node.querySelectorAll("img")) callback(image);
    }

    function watch(image) {
        if (!image.isConnected || watched.has(image) || watched.size >= MAX_OBSERVED_IMAGES) return;
        watched.add(image);
        intersection.observe(image);
    }

    function forget(image) {
        if (image.isConnected || !watched.delete(image)) return;
        intersection.unobserve(image);
        resize.unobserve(image);
        visible.delete(image);
    }

    const mutations = new MutationObserver(records => {
        for (const record of records) {
            for (const node of record.removedNodes) visit(node, forget);
            for (const node of record.addedNodes) visit(node, watch);
        }
        schedule();
    });
    mutations.observe(document.documentElement, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ["class", "style", "hidden", "src", "srcset", "sizes", "alt", "width", "height"],
    });
    visit(document.documentElement, watch);

    const events = new AbortController();
    const options = { capture: true, passive: true, signal: events.signal };
    for (const event of ["scroll", "resize", "load", "error", "transitionend", "animationend"]) {
        window.addEventListener(event, schedule, options);
    }

    return {
        host,
        mode: "ascii",
        dispose() {
            if (pending) cancelAnimationFrame(pending);
            resize.disconnect();
            intersection.disconnect();
            mutations.disconnect();
            events.abort();
            document.adoptedStyleSheets = document.adoptedStyleSheets.filter(sheet => sheet !== theme);
            host.remove();
            delete globalThis.watraTerminalView;
        },
    };

    function draw() {
        pending = 0;
        const viewport = host.getBoundingClientRect();
        const active = new Map();
        for (const image of visible) {
            if (active.size >= MAX_VISIBLE_IMAGES) break;
            if (!image.isConnected || !image.checkVisibility({ visibilityProperty: true })) continue;
            const rect = image.getBoundingClientRect();
            if (rect.width < 5 || rect.height < 5) continue;
            const clip = clippedBox(image, rect, viewport);
            if (!clip) continue;
            const { objectFit, objectPosition, borderRadius } = getComputedStyle(image);
            active.set(image, { rect, clip, objectFit, objectPosition, borderRadius });
        }
        // Read page geometry before changing the shadow overlay.
        for (const [image, geometry] of active) paint(image, viewport, geometry);
        for (const [image, { art }] of entries) {
            if (active.has(image)) continue;
            art.remove();
            entries.delete(image);
        }
    }

    function clippedBox(image, rect, viewport) {
        let left = Math.max(rect.left, viewport.left);
        let right = Math.min(rect.right, viewport.right);
        let top = Math.max(rect.top, viewport.top);
        let bottom = Math.min(rect.bottom, viewport.bottom);
        for (let parent = image.parentElement; parent && parent !== document.documentElement; parent = parent.parentElement) {
            const style = getComputedStyle(parent);
            if (style.overflowX === "visible" && style.overflowY === "visible") continue;
            const bounds = parent.getBoundingClientRect();
            if (style.overflowX !== "visible") {
                left = Math.max(left, bounds.left + parent.clientLeft);
                right = Math.min(right, bounds.left + parent.clientLeft + parent.clientWidth);
            }
            if (style.overflowY !== "visible") {
                top = Math.max(top, bounds.top + parent.clientTop);
                bottom = Math.min(bottom, bounds.top + parent.clientTop + parent.clientHeight);
            }
        }
        if (right <= left || bottom <= top) return null;
        return [top - rect.top, rect.right - right, rect.bottom - bottom, left - rect.left];
    }

    function paint(image, viewport, geometry) {
        const { rect, clip, objectFit, objectPosition, borderRadius } = geometry;
        let entry = entries.get(image);
        if (!entry) {
            const art = document.createElement("pre");
            layer.append(art);
            entry = { art };
            entries.set(image, entry);
        }
        const { art } = entry;
        const font = Math.max(6, Math.min(20, Math.max(rect.width / 57.6, rect.height / 60.48)));
        const columns = Math.max(1, Math.min(96, Math.floor(rect.width / (font * .6))));
        const rows = Math.max(1, Math.min(54, Math.floor(rect.height / (font * 1.12))));
        const alt = (image.getAttribute("alt") ?? "").trim().slice(0, 250);
        const signature = [
            image.currentSrc, image.complete, image.naturalWidth, image.naturalHeight,
            columns, rows, objectFit, objectPosition, rect.width, rect.height, alt,
        ];
        if (!entry.signature || signature.some((part, index) => part !== entry.signature[index])) {
            entry.signature = signature;
            const text = imageToAscii(image, geometry, columns, rows);
            art.textContent = text ?? (alt ? `[ ${alt} ]` : "[ IMG ]");
            art.classList.toggle("fallback", text === null);
        }
        Object.assign(art.style, {
            left: `${rect.left - viewport.left}px`,
            top: `${rect.top - viewport.top}px`,
            width: `${rect.width}px`,
            height: `${rect.height}px`,
            clipPath: `inset(${clip.map(value => `${value}px`).join(" ")})`,
            borderRadius,
            fontSize: art.classList.contains("fallback") ? "" : `${font}px`,
        });
    }

    function imageToAscii(image, geometry, columns, rows) {
        if (!context || !image.complete || !image.naturalWidth || !image.naturalHeight) return null;
        const { rect, objectFit, objectPosition } = geometry;
        const scaleX = rect.width / image.naturalWidth;
        const scaleY = rect.height / image.naturalHeight;
        let width = rect.width;
        let height = rect.height;
        if (objectFit !== "fill") {
            const contain = Math.min(scaleX, scaleY);
            const scale = {
                contain,
                cover: Math.max(scaleX, scaleY),
                none: 1,
                "scale-down": Math.min(1, contain),
            }[objectFit] ?? contain;
            width = image.naturalWidth * scale;
            height = image.naturalHeight * scale;
        }
        const [horizontal, vertical] = objectPosition.split(" ");
        const x = position(horizontal, rect.width - width);
        const y = position(vertical, rect.height - height);

        // Resetting the canvas also clears any origin taint from the previous image.
        canvas.width = columns;
        canvas.height = rows;
        try {
            context.drawImage(image, x * columns / rect.width, y * rows / rect.height,
                width * columns / rect.width, height * rows / rect.height);
            const { data } = context.getImageData(0, 0, columns, rows);
            const ramp = " .:-=+*#%@";
            const result = [];
            for (let row = 0; row < rows; row++) {
                let line = "";
                for (let column = 0; column < columns; column++) {
                    const i = (row * columns + column) * 4;
                    const light = (0.2126 * data[i] + 0.7152 * data[i + 1] + 0.0722 * data[i + 2]) / 255;
                    const alpha = data[i + 3] / 255;
                    line += alpha < .08 ? " " : ramp[Math.round(light ** .8 * alpha * (ramp.length - 1))];
                }
                result.push(line);
            }
            return result.join("\n");
        } catch {
            // Chromium does not allow reading pixels from an origin-tainted canvas.
            return null;
        }
    }

    function position(value, freeSpace) {
        if (value?.endsWith("%")) return freeSpace * Number.parseFloat(value) / 100;
        if (value?.endsWith("px")) return Number.parseFloat(value);
        return freeSpace / 2;
    }
}
