// Runs inside the page when you press Export. It reads the page's title, address and
// either the selected text or the main text, turns that into Markdown, and hands it back
// as one JSON string. It changes nothing on the page and sends nothing anywhere.
(function () {
  "use strict";
  var SKIP = {
    SCRIPT: 1, STYLE: 1, NOSCRIPT: 1, TEMPLATE: 1, SVG: 1, CANVAS: 1, IFRAME: 1,
    NAV: 1, FOOTER: 1, ASIDE: 1, FORM: 1, BUTTON: 1, INPUT: 1, SELECT: 1, TEXTAREA: 1
  };
  var BLOCK = {
    P: 1, DIV: 1, SECTION: 1, ARTICLE: 1, MAIN: 1, HEADER: 1, FIGURE: 1, FIGCAPTION: 1,
    TABLE: 1, TR: 1, DL: 1, DT: 1, DD: 1, ADDRESS: 1, DETAILS: 1, SUMMARY: 1
  };
  function abs(href) {
    try { return new URL(href, document.baseURI).href; } catch (e) { return href || ""; }
  }
  function inline(text) {
    return text.replace(/\s+/g, " ");
  }
  function walk(node, out, ctx) {
    if (node.nodeType === 3) {
      out.push(ctx.pre ? node.nodeValue : inline(node.nodeValue));
      return;
    }
    if (node.nodeType !== 1 && node.nodeType !== 11) return;
    var tag = node.nodeType === 1 ? node.tagName.toUpperCase() : "";
    if (SKIP[tag]) return;
    if (node.nodeType === 1 && node.hidden) return;
    var kids = function (c) {
      for (var i = 0; i < node.childNodes.length; i++) walk(node.childNodes[i], out, c || ctx);
    };
    var m = /^H([1-6])$/.exec(tag);
    if (m) {
      out.push("\n\n" + "######".slice(0, +m[1]) + " ");
      kids();
      out.push("\n\n");
    } else if (tag === "BR") {
      out.push(ctx.pre ? "\n" : "  \n");
    } else if (tag === "HR") {
      out.push("\n\n---\n\n");
    } else if (tag === "STRONG" || tag === "B") {
      out.push("**"); kids(); out.push("**");
    } else if (tag === "EM" || tag === "I") {
      out.push("_"); kids(); out.push("_");
    } else if (tag === "CODE" && !ctx.pre) {
      out.push("`"); kids(); out.push("`");
    } else if (tag === "PRE") {
      out.push("\n\n```\n"); kids({ pre: true, list: ctx.list }); out.push("\n```\n\n");
    } else if (tag === "A" && node.getAttribute("href") && !ctx.pre) {
      var start = out.length;
      kids();
      var label = out.splice(start).join("").trim();
      var href = abs(node.getAttribute("href"));
      out.push(label && !/^javascript:/i.test(href) ? "[" + label + "](" + href + ")" : label);
    } else if (tag === "IMG") {
      var src = node.getAttribute("src");
      if (src && !/^data:/i.test(src)) {
        out.push("![" + inline(node.getAttribute("alt") || "") + "](" + abs(src) + ")");
      }
    } else if (tag === "UL" || tag === "OL") {
      out.push("\n");
      var n = 0;
      for (var i = 0; i < node.children.length; i++) {
        var li = node.children[i];
        if (li.tagName.toUpperCase() !== "LI") continue;
        n++;
        var indent = new Array(ctx.list + 1).join("  ");
        out.push("\n" + indent + (tag === "OL" ? n + ". " : "- "));
        var s = out.length;
        for (var j = 0; j < li.childNodes.length; j++) {
          walk(li.childNodes[j], out, { pre: false, list: ctx.list + 1 });
        }
        var item = out.splice(s).join("").trim().replace(/\n{2,}/g, "\n");
        out.push(item);
      }
      out.push("\n\n");
    } else if (tag === "BLOCKQUOTE") {
      var b = out.length;
      kids();
      var quote = out.splice(b).join("").trim();
      out.push("\n\n> " + quote.replace(/\n/g, "\n> ") + "\n\n");
    } else if (tag === "TD" || tag === "TH") {
      kids(); out.push(" | ");
    } else if (tag === "LI") {
      out.push("\n- "); kids();
    } else if (BLOCK[tag]) {
      out.push("\n\n"); kids(); out.push("\n\n");
    } else {
      kids();
    }
  }
  function toMarkdown(root) {
    var out = [];
    walk(root, out, { pre: false, list: 0 });
    return out.join("")
      .replace(/[ \t]+\n/g, function (s) { return / {2}\n$/.test(s) ? "  \n" : "\n"; })
      .replace(/\n{3,}/g, "\n\n")
      .trim();
  }
  var selected = "";
  var sel = window.getSelection ? window.getSelection() : null;
  if (sel && sel.rangeCount > 0 && !sel.isCollapsed) {
    var box = document.createElement("div");
    for (var r = 0; r < sel.rangeCount; r++) box.appendChild(sel.getRangeAt(r).cloneContents());
    selected = toMarkdown(box) || String(sel).trim();
  }
  var root = document.querySelector("article") || document.querySelector("main") ||
    document.querySelector("[role=main]") || document.body;
  var d = new Date();
  var pad = function (x) { return (x < 10 ? "0" : "") + x; };
  return JSON.stringify({
    title: (document.title || "").trim(),
    url: location.href,
    selection: selected.length > 0,
    markdown: selected || (root ? toMarkdown(root) : ""),
    date: d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate()),
    time: pad(d.getHours()) + ":" + pad(d.getMinutes())
  });
})()
