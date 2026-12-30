// Service worker. Declared as `"type": "module"`, so a static import is fine here.
import init, { start_background } from "./wasm/graft_extension.js";

const ready = (async () => {
  await init();
  return start_background();
})();

// The content script asks the worker to confirm its own wasm is live, which is how the
// extension-page half of the CSP question gets answered observably.
chrome.runtime.onMessage.addListener((message, _sender, respond) => {
  if (message?.type !== "graft/ping") return false;
  ready.then((banner) => respond({ banner }));
  return true;
});
