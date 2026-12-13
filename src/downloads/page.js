// Added to every page by custom-browser (see src/downloads/mod.rs). Servo ignores the
// `download` attribute on links, so this turns clicks on download links into downloads.
// It only listens for clicks; it reads nothing from the page.
(function () {
  "use strict";
  if (window.__customBrowserDownloads) return;
  var MARK = "⁣custom-browser-download ";
  var log = console.log.bind(console);
  var counter = 0;

  function send(kind, body) {
    log(MARK + kind + " " + body);
  }

  // A file the page made itself: hand its bytes over in pieces. `back`: go back to the
  // page that opened it afterwards (when a tab ended up showing the file itself).
  function sendBlob(href, name, back) {
    fetch(href)
      .then(function (r) { return r.blob(); })
      .then(function (blob) { return blob.arrayBuffer().then(function (b) { return [blob, b]; }); })
      .then(function (pair) {
        var bytes = new Uint8Array(pair[1]);
        var id = "f" + Date.now() + "-" + (counter++);
        send("start", JSON.stringify({ id: id, name: name, type: pair[0].type || "" }));
        var CHUNK = 768 * 1024;
        for (var at = 0; at < bytes.length; at += CHUNK) {
          var part = bytes.subarray(at, Math.min(at + CHUNK, bytes.length));
          var text = "";
          for (var i = 0; i < part.length; i += 8192) {
            text += String.fromCharCode.apply(null, part.subarray(i, i + 8192));
          }
          send("chunk", id + " " + btoa(text));
        }
        send("end", id);
        if (back) history.back();
      })
      .catch(function (e) {
        send("failed", JSON.stringify({ url: href, name: name, reason: String(e) }));
      });
  }

  window.__customBrowserDownloads = { blob: sendBlob };

  // Servo doesn't know the `download` property of links yet. Pages (and libraries such
  // as FileSaver.js) check for it and fall back to opening the file in a tab when it is
  // missing, so add it: it reflects the attribute, as in other browsers.
  if (!("download" in HTMLAnchorElement.prototype)) {
    Object.defineProperty(HTMLAnchorElement.prototype, "download", {
      get: function () { return this.getAttribute("download") || ""; },
      set: function (value) { this.setAttribute("download", String(value)); },
      configurable: true,
      enumerable: true,
    });
  }

  function wantsDownload(a) {
    return a.hasAttribute("download");
  }

  function download(a) {
    var href = a.href;
    if (!href) return false;
    var name = a.getAttribute("download") || "";
    if (href.indexOf("blob:") === 0) {
      sendBlob(href, name);
    } else {
      send("link", JSON.stringify({ url: href, name: name }));
    }
    return true;
  }

  document.addEventListener("click", function (event) {
    if (event.defaultPrevented || event.button !== 0) return;
    if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    var target = event.target;
    var a = target && target.closest ? target.closest("a") : null;
    if (a && wantsDownload(a) && download(a)) event.preventDefault();
  }, false);

  // Sites often save generated files with a link that is never added to the page:
  // `a.download = "x.csv"; a.click()`. Its click never reaches the listener above.
  var click = HTMLAnchorElement.prototype.click;
  HTMLAnchorElement.prototype.click = function () {
    if (wantsDownload(this) && !this.isConnected && download(this)) return;
    return click.apply(this, arguments);
  };
})();
