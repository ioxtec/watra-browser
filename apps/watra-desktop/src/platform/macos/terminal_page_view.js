() => {
    const background = "#100b06";
    // Inherit high selector specificity while matching the root regardless of its ID.
    const root = ":root:is(html,#watra-terminal#watra-terminal#watra-terminal)";
    const theme = new CSSStyleSheet();
    theme.replaceSync(`
        ${root} {
            background: ${background} !important;
            color-scheme: dark !important;
        }
        ${root} :where(*),
        ${root} :where(*)::before,
        ${root} :where(*)::after {
            background: none !important;
            border-image: none !important;
            box-shadow: none !important;
            color: #ffcd84 !important;
            font-family: ui-monospace, Menlo, Monaco, Consolas, monospace !important;
            text-shadow: 0 0 .28em #f79b4538 !important;
        }
        ${root} :where(header, nav, [role="banner"], [role="navigation"], dialog, [role="dialog"], [role="alertdialog"], [aria-modal="true"]) {
            background-color: ${background} !important;
        }
        ${root} :where(a, a *) { color: #ffdf9e !important; }
        ${root} :where(a[href]) { text-decoration: underline !important; }
        ${root} :where(button, input, select, textarea) {
            background-color: ${background} !important;
            border-color: #7d5429 !important;
            accent-color: #eaaa52 !important;
        }
        ${root} :where(img, svg, canvas, video, iframe, embed, object, input[type="image"]) {
            filter: opacity(0) !important;
        }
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
            background: ${background};
            white-space: pre;
            font: 10px/1.12 ui-monospace, Menlo, Monaco, Consolas, monospace;
        }
        pre[hidden] { display: none; }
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
    const nearby = new Set();
    const images = new Map();
    const failed = new Set();
    const inFlight = new Map();
    const canvasBlocked = new WeakMap();
    let disposed = false;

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

    const prefetch = new IntersectionObserver(records => {
        for (const { target, isIntersecting } of records) {
            if (isIntersecting && watched.has(target)) nearby.add(target);
            else nearby.delete(target);
        }
    }, { rootMargin: "850px 0px" });

    function visit(node, callback) {
        if (node.nodeType !== Node.ELEMENT_NODE) return;
        if (node instanceof HTMLImageElement) callback(node);
        for (const candidate of node.querySelectorAll("img")) callback(candidate);
    }

    function watch(image) {
        if (!image.isConnected || watched.has(image) || watched.size >= MAX_OBSERVED_IMAGES) return;
        watched.add(image);
        intersection.observe(image);
        prefetch.observe(image);
    }

    function forget(image) {
        if (image.isConnected || !watched.delete(image)) return;
        intersection.unobserve(image);
        prefetch.unobserve(image);
        resize.unobserve(image);
        visible.delete(image);
        nearby.delete(image);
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
        attributeFilter: ["class", "style", "hidden", "src", "srcset", "sizes", "alt", "width", "height", "title", "aria-label", "id"],
    });
    visit(document.documentElement, watch);

    const events = new AbortController();
    const options = { capture: true, passive: true, signal: events.signal };
    for (const event of ["scroll", "resize", "load", "error", "pointerover", "pointerout", "transitionend", "animationend"]) {
        window.addEventListener(event, schedule, options);
    }
    return {
        host,
        mode: "ascii",
        pendingImages,
        acceptImage,
        dispose() {
            disposed = true;
            for (const bitmap of images.values()) bitmap.close();
            images.clear();
            prefetch.disconnect();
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
            if (!image.isConnected || !image.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
            const rect = image.getBoundingClientRect();
            if (rect.width < 18 || rect.height < 14) continue;
            // A graphic that extends past the page on both axes is typically a wallpaper.
            if (rect.width > viewport.width * 1.15 && rect.height > viewport.height) continue;
            const clip = clippedBox(image, rect, viewport);
            if (!clip) continue;
            const mask = visibleCells(image, rect, clip);
            if (!mask) continue;
            const { objectFit, objectPosition, borderRadius } = getComputedStyle(image);
            active.set(image, { rect, clip, mask, objectFit, objectPosition, borderRadius });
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

    function visibleCells(image, rect, clip) {
        const [top, right, bottom, left] = clip;
        const width = rect.width - left - right;
        const height = rect.height - top - bottom;
        const columns = Math.min(12, Math.ceil(width / 28));
        const rows = Math.min(9, Math.ceil(height / 24));
        const cells = [];
        for (let row = 0; row < rows; row++) {
            const y = top + row * height / rows;
            const yEnd = top + (row + 1) * height / rows;
            for (let column = 0; column < columns; column++) {
                const x = left + column * width / columns;
                const xEnd = left + (column + 1) * width / columns;
                const front = document.elementFromPoint(rect.left + (x + xEnd) / 2, rect.top + (y + yEnd) / 2);
                // Keep overlaid headlines, menus and other foreground content above the art.
                const clear = front?.contains(image);
                if (clear) cells.push([x, y, xEnd, yEnd]);
            }
        }
        if (!cells.length) return null;
        return { cells, full: cells.length === rows * columns };
    }

    function grid(rect) {
        const font = Math.max(6, Math.min(20, Math.max(rect.width / 57.6, rect.height / 60.48)));
        return {
            font,
            columns: Math.max(1, Math.min(96, Math.floor(rect.width / (font * .6)))),
            rows: Math.max(1, Math.min(54, Math.floor(rect.height / (font * 1.12)))),
        };
    }

    function paint(image, viewport, geometry) {
        const { rect, clip, objectFit, objectPosition, borderRadius } = geometry;
        let entry = entries.get(image);
        if (!entry) {
            const art = document.createElement("pre");
            art.hidden = true;
            layer.append(art);
            entry = { art };
            entries.set(image, entry);
        }
        const url = image.currentSrc;
        const bitmap = images.get(url);
        const signature = [
            url, image.complete, image.naturalWidth, image.naturalHeight,
            objectFit, objectPosition, rect.width, rect.height, !!bitmap,
        ].join("|");
        if (signature !== entry.signature) {
            entry.signature = signature;
            entry.content = readImage(image, bitmap, geometry);
        }
        const { art, content } = entry;
        art.hidden = !content;
        if (!content) return;
        const path = geometry.mask.full
            ? "inset(" + clip.map(value => value + "px").join(" ") + ")"
            : 'path("' + geometry.mask.cells.map(([x, y, xEnd, yEnd]) =>
                "M" + x + " " + y + "H" + xEnd + "V" + yEnd + "H" + x + "Z"
            ).join("") + '")';
        if (art.textContent !== content.text) art.textContent = content.text;
        art.dataset.terminalImage = bitmap ? "resource" : "local";
        Object.assign(art.style, {
            left: (rect.left - viewport.left) + "px",
            top: (rect.top - viewport.top) + "px",
            width: rect.width + "px",
            height: rect.height + "px",
            clipPath: path,
            borderRadius,
            fontSize: content.font + "px",
        });
    }

    function pendingImages() {
        if (disposed || document.visibilityState !== "visible") return [];
        const pending = [];
        for (const candidates of [visible, nearby]) {
            for (const image of candidates) {
                if (pending.length === 8) return pending;
                const src = image.currentSrc;
                if (!image.isConnected || !image.complete || !image.naturalWidth
                    || !/^https?:\/\//i.test(src) || src.length > 4096
                    || images.has(src) || failed.has(src) || inFlight.has(src)) continue;
                const url = new URL(src);
                if (url.username || url.password) continue;
                if (canvasBlocked.get(image) !== src
                    && (url.origin === location.origin || image.crossOrigin !== null)) continue;
                if (candidates === nearby && images.size + pending.length >= 40) return pending;
                inFlight.set(src, [image.naturalWidth, image.naturalHeight]);
                pending.push(src);
            }
        }
        return pending;
    }

    async function acceptImage(src, data) {
        const dimensions = inFlight.get(src);
        if (disposed || !dimensions) return;
        inFlight.delete(src);
        try {
            if (!data) throw new Error("Image resource unavailable");
            // Decode in the isolated world without inserting an image or requesting its URL.
            const bytes = Uint8Array.fromBase64(data);
            const [width, height] = dimensions;
            const scale = Math.min(1, 256 / Math.max(width, height));
            const bitmap = await createImageBitmap(new Blob([bytes]), {
                resizeWidth: Math.max(1, Math.round(width * scale)),
                resizeHeight: Math.max(1, Math.round(height * scale)),
            });
            if (disposed) {
                bitmap.close();
                return;
            }
            images.set(src, bitmap);
            if (images.size > 48) {
                const oldest = images.keys().next().value;
                images.get(oldest).close();
                images.delete(oldest);
            }
            schedule();
        } catch {
            failed.add(src);
            if (failed.size > 512) failed.delete(failed.values().next().value);
        }
    }

    function readImage(image, bitmap, geometry) {
        if (!image.complete || !image.naturalWidth || !image.naturalHeight) return null;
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

        const content = sample(grid(rect), (columns, rows) => {
            context.drawImage(bitmap ?? image, x * columns / rect.width, y * rows / rect.height,
                width * columns / rect.width, height * rows / rect.height);
        });
        if (!content && !bitmap) canvasBlocked.set(image, image.currentSrc);
        return content;
    }

    function sample({ font, columns, rows }, render) {
        if (!context) return null;
        // Resetting the canvas also clears any origin taint from the previous image.
        canvas.width = columns;
        canvas.height = rows;
        try {
            render(columns, rows);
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
            return { text: result.join("\n"), font };
        } catch {
            // An origin-tainted canvas needs the cached image bytes.
            return null;
        }
    }

    function position(value, freeSpace) {
        if (value?.endsWith("%")) return freeSpace * Number.parseFloat(value) / 100;
        if (value?.endsWith("px")) return Number.parseFloat(value);
        return freeSpace / 2;
    }
}
