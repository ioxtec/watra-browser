(url, x, y, timeoutMs) => {
    function placeScroll() {
        window.scrollTo({ left: x, top: y, behavior: 'instant' });
        return Math.abs(window.scrollX - x) < 1 && Math.abs(window.scrollY - y) < 1;
    }

    if (location.href !== url || placeScroll()) return;

    // The page can extend beyond its initial height after load.
    const deadline = performance.now() + timeoutMs;
    const listeners = new AbortController();
    let timer;

    function cancel() {
        clearTimeout(timer);
        listeners.abort();
    }

    function retry() {
        if (location.href !== url || performance.now() >= deadline || placeScroll()) {
            cancel();
            return;
        }
        timer = setTimeout(retry, 100);
    }

    function cancelAfterInput(event) {
        if (event.isTrusted) cancel();
    }

    const options = { capture: true, passive: true, signal: listeners.signal };
    for (const type of ['wheel', 'touchstart', 'pointerdown', 'keydown', 'pagehide']) {
        window.addEventListener(type, cancelAfterInput, options);
    }
    timer = setTimeout(retry, 100);
}
