// Declarative content scripts are classic scripts, so they cannot use a static `import`.
// Dynamic import works, which is why `content.js` and `wasm/*` are web-accessible.
(async () => {
  const { boot } = await import(chrome.runtime.getURL("content.js"));
  await boot(chrome.runtime.getURL("wasm/graft_extension.js"));
})();
