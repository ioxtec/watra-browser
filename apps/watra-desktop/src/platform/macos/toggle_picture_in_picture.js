async (closeOnly) => {
    try {
        if (document.pictureInPictureElement) {
            await document.exitPictureInPicture();
            return "closed";
        }
        if (closeOnly || !document.pictureInPictureEnabled) return "unavailable";

        let largestArea = 0;
        let candidate;
        for (const video of document.querySelectorAll("video")) {
            if (video.disablePictureInPicture || video.readyState < 2 || !video.videoWidth) continue;
            const bounds = video.getBoundingClientRect();
            const area = bounds.width * bounds.height;
            if (area > largestArea) {
                largestArea = area;
                candidate = video;
            }
        }
        if (!candidate) return "unavailable";
        await candidate.requestPictureInPicture();
        return "opened";
    } catch {
        return "unavailable";
    }
}
