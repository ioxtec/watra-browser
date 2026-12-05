async (mode) => {
    const automatic = mode === "automatic" || mode === "check-automatic";
    try {
        if (document.pictureInPictureElement) {
            if (automatic) return "unavailable";
            await document.exitPictureInPicture();
            return "closed";
        }
        if (mode === "close" || !document.pictureInPictureEnabled) return "unavailable";

        let largestArea = 0;
        let candidate;
        for (const video of document.querySelectorAll("video")) {
            if (video.disablePictureInPicture || video.readyState < 2 || !video.videoWidth) continue;
            if (automatic && (video.paused || video.ended || video.muted || video.volume === 0)) continue;
            const bounds = video.getBoundingClientRect();
            const area = bounds.width * bounds.height;
            if (area > largestArea) {
                largestArea = area;
                candidate = video;
            }
        }
        if (!candidate) return "unavailable";
        if (mode === "check-automatic") return "ready";
        await candidate.requestPictureInPicture();
        const signal = globalThis.watraPictureInPictureClosed;
        const lifecycle = new AbortController();
        const closed = (event) => {
            if (!event.isTrusted) return;
            lifecycle.abort();
            signal?.("closed");
        };
        candidate.addEventListener("leavepictureinpicture", closed, {signal: lifecycle.signal});
        addEventListener("pagehide", closed, {signal: lifecycle.signal});
        return "opened";
    } catch {
        return "unavailable";
    }
}
