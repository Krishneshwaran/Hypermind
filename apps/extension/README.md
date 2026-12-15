# apps/extension

Browser extension (Chrome, Edge, Brave; Manifest V3) for HyperMind (docs/17 section 3.1). Plain
JavaScript, no build step, no dependencies.

- **Popup:** save the current page (with a note and tags), or the selected text.
- **Right-click menu:** save the page, a link, the selected text, or an image (uploaded as a file).
- **Shortcut:** Alt+Shift+S saves the current page.

## Install (developer mode)

1. Open `chrome://extensions`, turn on **Developer mode**, click **Load unpacked** and choose this folder.
2. Open the extension's **Options**, enter the API address (default `http://127.0.0.1:8080`), and sign
   in with your HyperMind email and password. Allow access to that address when asked.
3. Pick the space to save into (your private "My mind" or a team).

The password is sent once to `POST /v1/auth/login`; only the session token is kept, in
`chrome.storage.local`. The extension only contacts the API address you entered
(`optional_host_permissions`, granted for that origin only).

Not built (roadmap D38): an automatic "remember pages I read" mode. It needs the privacy rules in D43
first.
