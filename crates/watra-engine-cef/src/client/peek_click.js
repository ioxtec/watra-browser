(() => {
    if (typeof globalThis.watraRequestLinkPreview !== "function") return;

    const preview = globalThis.watraRequestLinkPreview;
    window.addEventListener("click", (event) => {
        if (!event.isTrusted || !event.cancelable || event.defaultPrevented || event.button !== 0 ||
            !event.shiftKey || event.altKey || event.ctrlKey || event.metaKey) return;

        const target = event.composedPath().find((node) =>
            node instanceof HTMLAnchorElement || node instanceof HTMLButtonElement ||
            node instanceof HTMLInputElement || node instanceof HTMLSelectElement ||
            node instanceof HTMLTextAreaElement,
        );
        if (!(target instanceof HTMLAnchorElement) || target.isContentEditable ||
            !target.hasAttribute("href") || target.hasAttribute("download")) return;
        if (target.protocol !== "http:" && target.protocol !== "https:") return;

        const href = target.href;
        if (href.length > 8192) return;

        event.preventDefault();
        event.stopImmediatePropagation();
        preview(href);
    }, { capture: true });
})();
