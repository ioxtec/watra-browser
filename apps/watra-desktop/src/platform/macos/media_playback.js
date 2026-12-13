(() => {
    if (!["http:", "https:"].includes(location.protocol)) return;
    if (globalThis.watraControlMedia) return;

    const signal = globalThis.watraMediaPlayback;
    if (typeof signal !== "function") return;

    let current = null;
    let player = 0;
    let previous = "";
    let artworkSources = [];
    let artworkDirty = false;
    let artworkPixels = null;
    let publishedArtwork = null;
    const observer = new MutationObserver(() => {
        if (current && !current.isConnected) choose(null);
    });

    function sampleArtwork(metadata) {
        const sources = (metadata?.artwork || []).slice(0, 8)
            .map(image => image.src).filter(src => src.length <= 2048);
        if (!artworkDirty && sources.length === artworkSources.length &&
            sources.every((src, index) => src === artworkSources[index])) return artworkPixels;

        artworkDirty = false;
        artworkSources = sources;
        artworkPixels = null;
        if (!sources.length) return null;
        const images = document.images;
        for (let index = 0; index < Math.min(images.length, 256); index++) {
            const image = images[index];
            if (!image.complete || !image.naturalWidth || !sources.includes(image.currentSrc)) continue;
            try {
                const canvas = document.createElement("canvas");
                const edge = 32;
                const crop = Math.min(image.naturalWidth, image.naturalHeight);
                canvas.width = canvas.height = edge;
                const context = canvas.getContext("2d");
                if (!context) break;
                context.drawImage(image, (image.naturalWidth - crop) / 2,
                    (image.naturalHeight - crop) / 2, crop, crop, 0, 0, edge, edge);
                const pixels = context.getImageData(0, 0, edge, edge).data;
                artworkPixels = btoa(String.fromCharCode(...pixels));
                break;
            } catch (_) {
                // A cross-origin image without canvas access remains in the document.
            }
        }
        return artworkPixels;
    }

    function publish() {
        const media = current;
        const finite = value => Number.isFinite(value) && value >= 0;
        const connected = media?.isConnected;
        const metadata = connected ? navigator.mediaSession?.metadata : null;
        const label = value => value?.slice(0, 256).toWellFormed() || null;
        const state = connected ? {
            player,
            playing: !media.paused && !media.ended,
            elapsed: finite(media.currentTime) ? Math.floor(media.currentTime) : 0,
            duration: finite(media.duration) && media.duration >= 1 && media.seekable.length
                ? Math.floor(media.duration) : null,
            volume: media.muted ? 0 : Math.round(media.volume * 100),
            title: label(metadata?.title),
            artist: label(metadata?.artist),
        } : null;
        const artwork = sampleArtwork(metadata);
        const payload = JSON.stringify(state);
        if (payload === previous && artwork === publishedArtwork) return;
        previous = payload;
        if (state && artwork !== publishedArtwork) {
            state.artwork = artwork || "";
            signal(JSON.stringify(state));
        } else {
            signal(payload);
        }
        publishedArtwork = artwork;
    }

    function choose(media) {
        if (current !== media) {
            observer.disconnect();
            current = media;
            if (media) {
                player = (player + 1) >>> 0;
                observer.observe(document, { childList: true, subtree: true });
            }
        }
        publish();
    }

    function watch(event) {
        if (!event.isTrusted || !(event.target instanceof HTMLMediaElement)) return;
        const media = event.target;
        if (event.type === "playing") {
            if (media.isConnected) choose(media);
        } else if (media === current) {
            if (event.type === "emptied") choose(null);
            else publish();
        }
    }

    for (const type of ["playing", "pause", "ended", "timeupdate", "durationchange", "progress", "volumechange", "emptied"]) {
        document.addEventListener(type, watch, true);
    }
    document.addEventListener("load", event => {
        if (event.isTrusted && current && event.target instanceof HTMLImageElement &&
            artworkSources.includes(event.target.currentSrc)) {
            artworkDirty = true;
            publish();
        }
    }, true);
    addEventListener("pagehide", event => {
        if (event.isTrusted) choose(null);
    });
    addEventListener("pageshow", event => {
        if (event.isTrusted && event.persisted) findPlaying();
    });

    function findPlaying() {
        for (const media of document.querySelectorAll("audio, video")) {
            if (!media.paused && !media.ended) {
                choose(media);
                break;
            }
        }
    }

    globalThis.watraControlMedia = (expected, action, value) => {
        const media = current;
        if (!media?.isConnected || expected !== player) return;
        if (action === "play-pause") {
            if (media.paused || media.ended) media.play().catch(() => publish());
            else media.pause();
        } else if (action === "seek" && Number.isFinite(value)) {
            for (let index = 0; index < media.seekable.length; index++) {
                const end = media.seekable.end(index);
                if (value >= media.seekable.start(index) && value <= end) {
                    media.currentTime = value;
                    break;
                }
            }
        } else if (action === "volume" && Number.isFinite(value)) {
            const previousVolume = media.muted ? 0 : media.volume;
            media.volume = Math.min(1, Math.max(0, previousVolume + value / 100));
            media.muted = false;
        }
        publish();
    };

    findPlaying();
})();
