// Loaded as a module by `content-loader.js`. Kept separate so the wasm glue, which is itself
// an ES module, can be imported from a URL known only at runtime.
export async function boot(glueUrl) {
  const { default: init, start_content } = await import(glueUrl);
  await init();
  start_content();

  const reply = await chrome.runtime.sendMessage({ type: "graft/ping" });
  document.documentElement.setAttribute("data-graft-background", reply?.banner ?? "unavailable");
}
