// Ronnie's extension: the content script's requests passed on to Ronnie, which Chrome starts for each one
// (native messaging: only this extension may call it), Ronnie's colors for Outlook's theme; the toolbar's
// icon opens a new tab (Ronnie's page).
const HOST = "com.jellfedora.ronnie_claude";

chrome.runtime.onMessage.addListener((request, _sender, sendResponse) => {
  // Ronnie's colors, for Outlook's theme.
  if (request && request.type === "look") {
    fetch(chrome.runtime.getURL("look.json"), { cache: "no-store" })
      .then((r) => r.json())
      .then(sendResponse, () => sendResponse({ error: "look" }));
    return true;
  }
  chrome.runtime.sendNativeMessage(HOST, request, (response) => {
    if (chrome.runtime.lastError) {
      sendResponse({ error: "host", detail: chrome.runtime.lastError.message });
    } else {
      sendResponse(response || { error: "empty" });
    }
  });
  // Answered later.
  return true;
});

chrome.action.onClicked.addListener(() => chrome.tabs.create({}));
