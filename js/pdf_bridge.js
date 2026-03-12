// This module uses global `pdfjsLib`.
// If it's missing, we dynamically load pdf.js from CDN.

const PDFJS_CDN = "https://unpkg.com/pdfjs-dist@3.11.174/build/pdf.min.js";
const PDFJS_WORKER_CDN = "https://unpkg.com/pdfjs-dist@3.11.174/build/pdf.worker.min.js";
const HLJS_CDN = "https://cdn.jsdelivr.net/gh/highlightjs/cdn-release@11.11.1/build/highlight.min.js";
const HLJS_RUST_CDN = "https://cdn.jsdelivr.net/gh/highlightjs/cdn-release@11.11.1/build/languages/rust.min.js";
const HLJS_THEME_CDN = "https://cdn.jsdelivr.net/gh/highlightjs/cdn-release@11.11.1/build/styles/github.min.css";
const ARTIFACT_WRAP_COLUMN = 110;

const debugState = { enabled: false };
const highlightState = new Map(); // page -> tokenIndexes[]
const agentHighlightState = new Map(); // page -> tokenIndexes[]
const charHighlightState = new Map(); // page -> [{start,end}]
const agentCharHighlightState = new Map(); // page -> [{start,end}]
const charBoxesByPage = new Map(); // page -> [{start,end,x,y,width,height}]
const linkHighlightStateByPage = new Map(); // page -> [{token_indexes, color, link_id}] (legacy)
const linkPdfCharState = []; // [{line_start, col_start, line_end, col_end, display_text, color, link_id}]
const agentTaskIndicatorState = []; // [{req_id, charRanges, status, queue_pos}]
let activeRenderToken = 0;
const artifactState = {
  docId: "doc",
  text: "",
  index: [],
};

export function setDebugMode(enabled) {
  debugState.enabled = !!enabled;
  const root = document.getElementById("pdf-root");
  if (root) {
    root.classList.toggle("debug-enabled", debugState.enabled);
  }
}

async function ensurePdfJsLoaded() {
  if (window.pdfjsLib) return;

  await new Promise((resolve, reject) => {
    const existing = document.querySelector("script[data-pdfjs='cdn']");
    if (existing) {
      existing.addEventListener("load", () => resolve(), { once: true });
      existing.addEventListener("error", () => reject(new Error("Failed loading pdf.js script")), { once: true });
      return;
    }

    const script = document.createElement("script");
    script.src = PDFJS_CDN;
    script.async = true;
    script.dataset.pdfjs = "cdn";
    script.onload = () => resolve();
    script.onerror = () => reject(new Error("Failed loading pdf.js script"));
    document.head.appendChild(script);
  });

  if (!window.pdfjsLib) {
    throw new Error("pdf.js loaded but window.pdfjsLib is still missing");
  }
}

async function loadScriptOnce(tag, src) {
  const selector = `script[data-hljs='${tag}']`;
  await new Promise((resolve, reject) => {
    const existing = document.querySelector(selector);
    if (existing) {
      existing.addEventListener("load", () => resolve(), { once: true });
      existing.addEventListener("error", () => reject(new Error(`Failed loading script: ${src}`)), { once: true });
      if (existing.dataset.loaded === "1") resolve();
      return;
    }

    const script = document.createElement("script");
    script.src = src;
    script.async = true;
    script.dataset.hljs = tag;
    script.onload = () => {
      script.dataset.loaded = "1";
      resolve();
    };
    script.onerror = () => reject(new Error(`Failed loading script: ${src}`));
    document.head.appendChild(script);
  });
}

function loadStyleOnce(selector, href) {
  if (document.querySelector(selector)) return;
  const link = document.createElement("link");
  link.rel = "stylesheet";
  link.href = href;
  link.dataset.hljs = "theme";
  document.head.appendChild(link);
}

async function ensureHighlightJsLoaded() {
  if (window.hljs && window.hljs.getLanguage && window.hljs.getLanguage("rust")) return;
  await loadScriptOnce("core", HLJS_CDN);
  await loadScriptOnce("rust", HLJS_RUST_CDN);
  loadStyleOnce("link[data-hljs='theme']", HLJS_THEME_CDN);

  if (!window.hljs || !window.hljs.getLanguage || !window.hljs.getLanguage("rust")) {
    throw new Error("highlight.js core did not initialize");
  }
}

export async function renderHighlightedCode(codeId, codeText, language) {
  await ensureHighlightJsLoaded();
  const codeEl = document.getElementById(codeId);
  if (!codeEl) throw new Error(`Missing code element #${codeId}`);

  codeEl.textContent = codeText || "";
  delete codeEl.dataset.highlighted;

  const lang = language || "plaintext";
  for (const cls of Array.from(codeEl.classList)) {
    if (cls.startsWith("language-")) {
      codeEl.classList.remove(cls);
    }
  }
  codeEl.classList.add(`language-${lang}`);
  window.hljs.highlightElement(codeEl);
}

function safeDocIdFromUrl(url) {
  const withoutQuery = (url || "doc").split(/[?#]/)[0] || "doc";
  const raw = withoutQuery.split("/").pop() || "doc";
  const noExt = raw.replace(/\.[^.]+$/, "");
  return noExt.replace(/[^a-zA-Z0-9_-]/g, "_") || "doc";
}

function toRawTokens(items, viewport, pageNum) {
  return items.map((item, sourceIndex) => {
    const tx = window.pdfjsLib.Util.transform(viewport.transform, item.transform);
    const x = tx[4];
    const height = item.height * viewport.scale;
    const y = tx[5] - height;
    const width = item.width * viewport.scale;

    return {
      id: `p${pageNum}-s${sourceIndex}`,
      text: item.str || "",
      x,
      y,
      width,
      height,
      source_index: sourceIndex,
      mcid: extractItemMcid(item),
    };
  });
}

function extractItemMcid(item) {
  if (typeof item.mcid === "number") return item.mcid;
  if (typeof item.markedContentId === "number") return item.markedContentId;
  if (item.markedContent && typeof item.markedContent.id === "number") return item.markedContent.id;
  return null;
}

function median(values) {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 0 ? (sorted[mid - 1] + sorted[mid]) / 2 : sorted[mid];
}

function colorWithAlpha(hex, alpha) {
  const r = parseInt(hex.slice(1, 3), 16);
  const g = parseInt(hex.slice(3, 5), 16);
  const b = parseInt(hex.slice(5, 7), 16);
  return `rgba(${r},${g},${b},${alpha})`;
}

function detectColumns(rawTokens) {
  const useful = rawTokens
    .filter((t) => t.text.trim().length > 0)
    .sort((a, b) => a.x - b.x);

  if (useful.length < 8) {
    return [{ id: 0, minX: -Infinity, maxX: Infinity, centerX: 0 }];
  }

  const widths = useful.map((t) => Math.max(1, t.width));
  const gaps = [];
  for (let i = 1; i < useful.length; i += 1) {
    gaps.push(useful[i].x - useful[i - 1].x);
  }

  const splitThreshold = Math.max(median(widths) * 2.5, median(gaps) * 2.2, 45);
  const splits = [];

  for (let i = 1; i < useful.length; i += 1) {
    const gap = useful[i].x - useful[i - 1].x;
    if (gap > splitThreshold) {
      splits.push((useful[i].x + useful[i - 1].x) / 2);
    }
  }

  if (splits.length === 0) {
    return [{ id: 0, minX: -Infinity, maxX: Infinity, centerX: median(useful.map((t) => t.x)) }];
  }

  const bounds = [-Infinity, ...splits, Infinity];
  const columns = [];
  for (let i = 1; i < bounds.length; i += 1) {
    const minX = bounds[i - 1];
    const maxX = bounds[i];
    const members = useful.filter((t) => t.x > minX && t.x <= maxX);
    columns.push({
      id: i - 1,
      minX,
      maxX,
      centerX: members.length ? median(members.map((m) => m.x)) : (minX + maxX) / 2,
    });
  }

  return columns;
}

function assignLineIds(tokensInColumn) {
  const sorted = [...tokensInColumn].sort((a, b) => a.y - b.y || a.source_index - b.source_index);
  if (sorted.length === 0) return new Map();

  const heights = sorted.map((t) => Math.max(1, t.height));
  const lineThreshold = Math.max(2.0, median(heights) * 0.7);

  const lineBySource = new Map();
  let lineId = 0;
  let anchorY = sorted[0].y;

  for (const token of sorted) {
    if (Math.abs(token.y - anchorY) > lineThreshold) {
      lineId += 1;
      anchorY = token.y;
    }
    lineBySource.set(token.source_index, lineId);
  }

  return lineBySource;
}

function buildLayoutOrderedTokens(rawTokens) {
  const columns = detectColumns(rawTokens);
  const tokenWithCol = rawTokens.map((token) => {
    const col = columns.find((c) => token.x > c.minX && token.x <= c.maxX) || columns[0];
    return { ...token, _colId: col.id, _colCenterX: col.centerX };
  });

  const lineBySource = new Map();
  const columnBySource = new Map();

  for (const col of columns) {
    const inCol = tokenWithCol.filter((t) => t._colId === col.id);
    const lineMap = assignLineIds(inCol);
    for (const token of inCol) {
      columnBySource.set(token.source_index, token._colId);
    }
    for (const [sourceIndex, lineId] of lineMap.entries()) {
      lineBySource.set(sourceIndex, lineId);
    }
  }

  const ordered = tokenWithCol
    .map((token) => ({ ...token, _lineId: lineBySource.get(token.source_index) ?? 0 }))
    .sort(
      (a, b) =>
        a._colCenterX - b._colCenterX ||
        a._lineId - b._lineId ||
        a.source_index - b.source_index,
    );

  return {
    tokens: ordered.map((t) => ({
      id: t.id,
      text: t.text,
      x: t.x,
      y: t.y,
      width: t.width,
      height: t.height,
      source_index: t.source_index,
      mcid: t.mcid,
    })),
    columns,
    columnBySource,
    lineBySource,
  };
}

function extractNodeMcid(node) {
  if (!node || typeof node !== "object") return null;
  if (typeof node.mcid === "number") return node.mcid;
  if (typeof node.id === "number") return node.id;
  return null;
}

function collectTreeMcids(node, out) {
  if (!node) return;
  if (Array.isArray(node)) {
    for (const child of node) collectTreeMcids(child, out);
    return;
  }

  const mcid = extractNodeMcid(node);
  if (mcid !== null) out.push(mcid);

  if (node.children) collectTreeMcids(node.children, out);
  if (node.k) collectTreeMcids(node.k, out);
}

async function deriveStructOrder(page, rawTokens) {
  if (typeof page.getStructTree !== "function") return null;

  let structTree = null;
  try {
    structTree = await page.getStructTree();
  } catch {
    return null;
  }
  if (!structTree) return null;

  const mcidToSources = new Map();
  for (const token of rawTokens) {
    if (token.mcid === null) continue;
    const arr = mcidToSources.get(token.mcid) || [];
    arr.push(token.source_index);
    mcidToSources.set(token.mcid, arr);
  }
  if (mcidToSources.size === 0) return null;

  const treeMcids = [];
  collectTreeMcids(structTree, treeMcids);
  if (treeMcids.length === 0) return null;

  const sourceIndexToToken = new Map(rawTokens.map((t) => [t.source_index, t]));
  const used = new Set();
  const ordered = [];

  for (const mcid of treeMcids) {
    const sourceIndexes = mcidToSources.get(mcid);
    if (!sourceIndexes) continue;
    for (const sourceIndex of sourceIndexes) {
      if (used.has(sourceIndex)) continue;
      const token = sourceIndexToToken.get(sourceIndex);
      if (!token) continue;
      used.add(sourceIndex);
      ordered.push(token);
    }
  }

  if (ordered.length < Math.max(4, Math.floor(rawTokens.length * 0.3))) {
    return null;
  }

  const remaining = rawTokens
    .filter((t) => !used.has(t.source_index))
    .sort((a, b) => a.source_index - b.source_index);

  return [...ordered, ...remaining];
}

function tokenPayload(canonicalTokens) {
  return canonicalTokens.map((token, tokenIndex) => ({
    id: token.id,
    text: token.text,
    source_index: token.source_index,
    token_index: tokenIndex,
    char_start: 0,
    char_end: 0,
  }));
}

function needsSpace(prev, current) {
  const startsNoSpace = [".", ",", ";", ":", "!", "?", ")", "]", "}", "'"];
  const endsNoSpace = ["(", "[", "{", "\"", "'"];
  return !startsNoSpace.some((p) => current.startsWith(p)) && !endsNoSpace.some((p) => prev.endsWith(p));
}

function buildPageTextAndRanges(canonicalTokens) {
  let text = "";
  const ranges = [];
  let prev = "";
  let lineLen = 0;

  canonicalTokens.forEach((token, tokenIndex) => {
    const current = (token.text || "").trim();
    if (!current) {
      ranges[tokenIndex] = { start: text.length, end: text.length };
      return;
    }

    const needSpace = text.length > 0 && needsSpace(prev, current);
    const projected = lineLen + (needSpace ? 1 : 0) + current.length;
    if (lineLen > 0 && projected > ARTIFACT_WRAP_COLUMN) {
      text += "\n";
      lineLen = 0;
    }

    if (lineLen > 0 && needSpace) {
      text += " ";
      lineLen += 1;
    }
    const start = text.length;
    text += current;
    const end = text.length;
    ranges[tokenIndex] = { start, end };
    lineLen += current.length;
    prev = current;
  });

  return { text, ranges };
}

export function getResultsPayload() {
  return {
    text: artifactState.text,
    index: artifactState.index,
  };
}

function offsetToLineCol(text, offset) {
  const safeOffset = Math.max(0, Math.min(offset, text.length));
  let line = 1;
  let col = 1;
  for (let i = 0; i < safeOffset; i += 1) {
    const ch = text[i];
    if (ch === "\n") {
      line += 1;
      col = 1;
    } else {
      col += 1;
    }
  }
  return { line, col };
}

function lineColToOffset(text, line, col) {
  const targetLine = Math.max(1, Number(line) || 1);
  const targetCol = Math.max(1, Number(col) || 1);

  let currentLine = 1;
  let currentCol = 1;
  for (let i = 0; i < text.length; i += 1) {
    if (currentLine === targetLine && currentCol === targetCol) {
      return i;
    }
    const ch = text[i];
    if (ch === "\n") {
      currentLine += 1;
      currentCol = 1;
    } else {
      currentCol += 1;
    }
  }
  return text.length;
}

export function getSelectionLineColumns(page, tokenStart, tokenEnd) {
  const pageNum = Number(page);
  const start = Number(tokenStart);
  const end = Number(tokenEnd);

  if (!Number.isFinite(pageNum) || !Number.isFinite(start) || !Number.isFinite(end) || end <= start) {
    throw new Error("Invalid selection inputs for line/column mapping");
  }

  const matches = artifactState.index.filter(
    (entry) => entry.page === pageNum && entry.token_index >= start && entry.token_index < end,
  );
  if (matches.length === 0) {
    throw new Error("No artifact index entries for selected token range");
  }

  let charStart = Number.POSITIVE_INFINITY;
  let charEnd = 0;
  for (const entry of matches) {
    if (typeof entry.char_start === "number") charStart = Math.min(charStart, entry.char_start);
    if (typeof entry.char_end === "number") charEnd = Math.max(charEnd, entry.char_end);
  }
  if (!Number.isFinite(charStart)) {
    throw new Error("Selection has no usable character range");
  }

  const startLc = offsetToLineCol(artifactState.text, charStart);
  const endOffset = Math.max(charStart, charEnd - 1);
  const endLc = offsetToLineCol(artifactState.text, endOffset);
  return {
    line_start: startLc.line,
    col_start: startLc.col,
    line_end: endLc.line,
    col_end: endLc.col,
    char_start: charStart,
    char_end: charEnd,
  };
}

function resolveByOffsets(startOffset, endOffset) {
  const start = Math.max(0, Math.min(startOffset, artifactState.text.length));
  const end = Math.max(start, Math.min(endOffset, artifactState.text.length));
  const byPage = new Map();

  for (const entry of artifactState.index) {
    if (entry.char_end <= start || entry.char_start >= end) continue;
    const arr = byPage.get(entry.page) || [];
    arr.push(entry.token_index);
    byPage.set(entry.page, arr);
  }

  return Array.from(byPage.entries())
    .map(([page, tokenIndexes]) => ({
      page,
      token_indexes: [...new Set(tokenIndexes)].sort((a, b) => a - b),
    }))
    .filter((x) => x.token_indexes.length > 0);
}

function resolveCharRangesByOffsets(startOffset, endOffset) {
  const start = Math.max(0, Math.min(startOffset, artifactState.text.length));
  const end = Math.max(start + 1, Math.min(endOffset, artifactState.text.length));
  const byPage = new Map();

  for (const entry of artifactState.index) {
    if (entry.char_end <= start || entry.char_start >= end) continue;
    const overlapStart = Math.max(start, entry.char_start);
    const overlapEnd = Math.min(end, entry.char_end);
    if (overlapEnd <= overlapStart) continue;
    const current = byPage.get(entry.page) || { start: Number.POSITIVE_INFINITY, end: 0 };
    current.start = Math.min(current.start, overlapStart);
    current.end = Math.max(current.end, overlapEnd);
    byPage.set(entry.page, current);
  }

  return Array.from(byPage.entries())
    .map(([page, range]) => ({ page, start: range.start, end: range.end }))
    .filter((x) => Number.isFinite(x.start) && x.end > x.start);
}

function ensureCharLayer(page) {
  const root = document.querySelector(`#pdf-root .pdf-page:nth-child(${page})`);
  if (!root) return null;
  let layer = root.querySelector(".charLayer");
  if (!layer) {
    layer = document.createElement("div");
    layer.className = "charLayer";
    root.appendChild(layer);
  }
  return layer;
}

function renderCharHighlights(page, ranges, className) {
  const layer = ensureCharLayer(page);
  if (!layer) return;
  layer.innerHTML = "";

  const boxes = charBoxesByPage.get(page) || [];
  const wanted = ranges || [];
  if (wanted.length === 0) return;

  for (const box of boxes) {
    const hit = wanted.some((range) => box.end > range.start && box.start < range.end);
    if (!hit) continue;
    const el = document.createElement("div");
    el.className = className;
    el.style.left = `${box.x}px`;
    el.style.top = `${box.y}px`;
    el.style.width = `${Math.max(1, box.width)}px`;
    el.style.height = `${Math.max(1, box.height)}px`;
    layer.appendChild(el);
  }
}

// Converts (line, col, display_text) to {start, end} char offsets in artifactState.text.
// Refines the range using text search (normalized, whitespace-tolerant) when possible.
function resolveSelectionToCharRange(lineStart, colStart, lineEnd, colEnd, selectedText) {
  let startOffset = lineColToOffset(artifactState.text, lineStart, colStart);
  let endOffset = lineColToOffset(artifactState.text, lineEnd, colEnd);
  if (endOffset < startOffset) { const tmp = startOffset; startOffset = endOffset; endOffset = tmp; }
  if (endOffset === startOffset) { endOffset = Math.min(artifactState.text.length, startOffset + 1); }

  if (selectedText && selectedText.trim()) {
    const searchWindow = 2200;
    const localStart = Math.max(0, startOffset - searchWindow);
    const localEnd = Math.min(artifactState.text.length, endOffset + searchWindow);
    const haystack = artifactState.text.slice(localStart, localEnd);
    const needle = selectedText.trim();

    function normChars(s) {
      return s
        .replace(/[\u2010-\u2015\u2212\u00ad\uff0d]/g, '-')
        .replace(/[\u2018\u2019\u02bc]/g, "'")
        .replace(/[\u201c\u201d\u00ab\u00bb]/g, '"')
        .replace(/\u00a0/g, ' ')
        .replace(/[\r\f\v]/g, '\n');
    }

    const normNeedle = normChars(needle);
    const normHaystack = normChars(haystack);
    let bestPos = -1;
    let bestMatchLen = needle.length;
    let bestDistance = Number.POSITIVE_INFINITY;

    function tryMatch(h, n, matchLen) {
      let from = 0;
      while (from <= h.length) {
        const pos = h.indexOf(n, from);
        if (pos < 0) break;
        const distance = Math.abs((localStart + pos) - startOffset);
        if (distance < bestDistance) { bestDistance = distance; bestPos = pos; bestMatchLen = matchLen; }
        from = pos + 1;
      }
    }

    tryMatch(haystack, needle, needle.length);
    tryMatch(normHaystack, normNeedle, normNeedle.length);
    if (bestPos < 0) {
      try {
        const escaped = normNeedle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/[ \n]+/g, '\\s+');
        const re = new RegExp(escaped, 'g');
        let m;
        while ((m = re.exec(normHaystack)) !== null) {
          const distance = Math.abs((localStart + m.index) - startOffset);
          if (distance < bestDistance) { bestDistance = distance; bestPos = m.index; bestMatchLen = m[0].length; }
        }
      } catch (_) {}
    }

    if (bestPos >= 0) { startOffset = localStart + bestPos; endOffset = localStart + bestPos + bestMatchLen; }
  }

  return { start: startOffset, end: endOffset };
}

export function resolveAgentSelectionToHighlights(lineStart, colStart, lineEnd, colEnd, selectedText) {
  const { start, end } = resolveSelectionToCharRange(lineStart, colStart, lineEnd, colEnd, selectedText);
  const charRanges = resolveCharRangesByOffsets(start, end);
  agentCharHighlightState.clear();
  for (const range of charRanges) {
    agentCharHighlightState.set(range.page, [{ start: range.start, end: range.end }]);
  }
  return resolveByOffsets(start, end);
}

function ensureLinkCharLayer(page) {
  const root = document.querySelector(`#pdf-root .pdf-page:nth-child(${page})`);
  if (!root) return null;
  let layer = root.querySelector(".linkCharLayer");
  if (!layer) {
    layer = document.createElement("div");
    layer.className = "linkCharLayer";
    root.appendChild(layer);
  }
  return layer;
}

function applyLinkPdfCharHighlightsToPage(page, precomputed) {
  const layer = ensureLinkCharLayer(page);
  if (!layer) return;
  layer.innerHTML = "";
  const boxes = charBoxesByPage.get(page) || [];

  // Collect per-link ranges for this page
  const linkRanges = precomputed
    .map(h => ({ link_id: h.link_id, color: h.color, range: h.charRanges.find(r => r.page === page) }))
    .filter(x => x.range);
  if (linkRanges.length === 0) return;

  // Render per-link char highlights so hover can identify them by link ID.
  for (const { link_id, color, range } of linkRanges) {
    for (const box of boxes) {
      if (box.end <= range.start || box.start >= range.end) continue;
      const el = document.createElement("div");
      el.className = "link-char-highlight";
      el.dataset.linkId = String(link_id);
      el.style.left = `${box.x}px`;
      el.style.top = `${box.y}px`;
      el.style.width = `${Math.max(1, box.width)}px`;
      el.style.height = `${Math.max(1, box.height)}px`;
      el.style.background = colorWithAlpha(color, 0.28);
      layer.appendChild(el);
    }
  }

  // Add per-link invisible anchors for spline endpoint positioning
  for (const { link_id, color, range } of linkRanges) {
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    let hasBoxes = false;
    for (const box of boxes) {
      if (box.end <= range.start || box.start >= range.end) continue;
      minX = Math.min(minX, box.x);
      minY = Math.min(minY, box.y);
      maxX = Math.max(maxX, box.x + Math.max(1, box.width));
      maxY = Math.max(maxY, box.y + Math.max(1, box.height));
      hasBoxes = true;
    }
    if (hasBoxes) {
      const anchor = document.createElement("div");
      anchor.className = "link-char-anchor";
      anchor.dataset.linkId = String(link_id);
      anchor.dataset.color = color || '';
      anchor.style.left = `${minX}px`;
      anchor.style.top = `${minY}px`;
      anchor.style.width = `${maxX - minX}px`;
      anchor.style.height = `${maxY - minY}px`;
      layer.appendChild(anchor);
    }
  }
}

function applyLinkPdfCharHighlightsAllPages() {
  const resolved = linkPdfCharState.map(h => {
    const offsets = resolveSelectionToCharRange(h.line_start, h.col_start, h.line_end, h.col_end, h.display_text);
    const charRanges = resolveCharRangesByOffsets(offsets.start, offsets.end);
    return { link_id: h.link_id, color: h.color, charRanges };
  });
  for (const page of charBoxesByPage.keys()) {
    applyLinkPdfCharHighlightsToPage(page, resolved);
  }
}

export function setLinkPdfCharHighlights(highlightsJson) {
  const highlights = JSON.parse(highlightsJson);
  linkPdfCharState.length = 0;
  for (const h of highlights) linkPdfCharState.push(h);
  applyLinkPdfCharHighlightsAllPages();
}

function ensureAgentTaskLayer(page) {
  const root = document.querySelector(`#pdf-root .pdf-page:nth-child(${page})`);
  if (!root) return null;
  let layer = root.querySelector(".agentTaskLayer");
  if (!layer) {
    layer = document.createElement("div");
    layer.className = "agentTaskLayer";
    root.appendChild(layer);
  }
  return layer;
}

function applyAgentTaskIndicatorsToPage(page, precomputed) {
  const layer = ensureAgentTaskLayer(page);
  if (!layer) return;
  layer.innerHTML = "";
  const boxes = charBoxesByPage.get(page) || [];

  for (const { status, queue_pos, range } of precomputed) {
    if (!range) continue;
    if (status === "active") {
      for (const box of boxes) {
        if (box.end <= range.start || box.start >= range.end) continue;
        const el = document.createElement("div");
        el.className = "agent-task-pulse";
        el.style.left = `${box.x}px`;
        el.style.top = `${box.y}px`;
        el.style.width = `${Math.max(1, box.width)}px`;
        el.style.height = `${Math.max(1, box.height)}px`;
        layer.appendChild(el);
      }
    }
    // badge for both active and queued
    const first = boxes.find(b => b.start >= range.start && b.start < range.end);
    if (first) {
      const badge = document.createElement("div");
      badge.className = "agent-task-badge";
      badge.textContent = String(queue_pos);
      badge.style.left = `${first.x}px`;
      badge.style.top = `${first.y}px`;
      layer.appendChild(badge);
    }
  }
}

function applyAgentTaskIndicatorsAllPages() {
  const precomputed = agentTaskIndicatorState.map(t => {
    const offsets = resolveSelectionToCharRange(t.line_start, t.col_start, t.line_end, t.col_end, "");
    const charRanges = resolveCharRangesByOffsets(offsets.start, offsets.end);
    return { ...t, charRanges };
  });
  for (const page of charBoxesByPage.keys()) {
    applyAgentTaskIndicatorsToPage(page, precomputed.map(p => ({
      ...p,
      range: p.charRanges.find(r => r.page === page),
    })));
  }
}

// ---- Doc overlay helpers ----

function getDocPreElement() {
  return document.getElementById('doc-view-pre');
}

function ensureDocPreRelative() {
  const pre = getDocPreElement();
  if (pre && getComputedStyle(pre).position === 'static') {
    pre.style.position = 'relative';
  }
  return pre;
}

// Return { top, height } in pixels relative to `pre` for the given 1-based line range.
// Uses the Range API so wrapping lines (white-space: pre-wrap) are handled correctly.
function getDocLinePixelBounds(pre, lineStart, lineEnd) {
  // Find the largest text node — the document content. Overlay divs may also be children,
  // so we pick the text node with the most characters.
  const walker = document.createTreeWalker(pre, NodeFilter.SHOW_TEXT);
  let textNode = null, bestLen = 0, node;
  while ((node = walker.nextNode())) {
    if (node.textContent.length > bestLen) { bestLen = node.textContent.length; textNode = node; }
  }
  if (!textNode) return null;

  const text = textNode.textContent;

  // Returns char offset of the start of the given 1-based line number.
  function lineOffset(n) {
    if (n <= 1) return 0;
    let line = 1;
    for (let i = 0; i < text.length; i++) {
      if (text[i] === '\n' && ++line === n) return i + 1;
    }
    return text.length;
  }

  const startOff = lineOffset(lineStart);
  const endLineOff = lineOffset(lineEnd);
  let endOff = endLineOff;
  while (endOff < text.length && text[endOff] !== '\n') endOff++;
  if (endOff <= startOff) endOff = Math.min(startOff + 1, text.length);

  try {
    const range = document.createRange();
    range.setStart(textNode, Math.min(startOff, text.length));
    range.setEnd(textNode, Math.min(endOff, text.length));
    const rects = Array.from(range.getClientRects());
    if (!rects.length) return null;
    const preRect = pre.getBoundingClientRect();
    const topAbs = Math.min(...rects.map(r => r.top));
    const botAbs = Math.max(...rects.map(r => r.bottom));
    return { top: topAbs - preRect.top + pre.scrollTop, height: botAbs - topAbs };
  } catch (_) { return null; }
}

export function applyDocLinkHighlights(json) {
  clearDocLinkHighlightsInternal();
  const highlights = JSON.parse(json);
  const pre = ensureDocPreRelative();
  if (!pre) return;
  for (const h of highlights) {
    const bounds = getDocLinePixelBounds(pre, h.line_start, h.line_end);
    if (!bounds) continue;
    const el = document.createElement('div');
    el.className = 'doc-link-highlight';
    el.dataset.linkId = String(h.link_id);
    el.style.backgroundColor = colorWithAlpha(h.color, 0.15);
    el.style.borderLeft = `3px solid ${h.color}`;
    el.style.top = `${bounds.top}px`;
    el.style.height = `${bounds.height}px`;
    pre.appendChild(el);
  }
}

function clearDocLinkHighlightsInternal() {
  const pre = getDocPreElement();
  if (pre) pre.querySelectorAll('.doc-link-highlight').forEach(el => el.remove());
}

export function clearDocLinkHighlights() {
  clearDocLinkHighlightsInternal();
}

// ---- Doc task indicators ----

const docTaskIndicatorState = [];

export function setDocTaskIndicators(json) {
  docTaskIndicatorState.length = 0;
  const tasks = JSON.parse(json);
  for (const t of tasks) docTaskIndicatorState.push(t);
  applyDocTaskIndicators();
}

function applyDocTaskIndicators() {
  const pre = ensureDocPreRelative();
  if (!pre) return;
  pre.querySelectorAll('.doc-task-pulse, .doc-task-badge').forEach(el => el.remove());
  const paddingLeft = parseFloat(getComputedStyle(pre).paddingLeft) || 12;
  for (const t of docTaskIndicatorState) {
    const bounds = getDocLinePixelBounds(pre, t.line_start, t.line_end);
    if (!bounds) continue;
    if (t.status === 'active') {
      const pulse = document.createElement('div');
      pulse.className = 'doc-task-pulse';
      pulse.style.top = `${bounds.top}px`;
      pulse.style.height = `${bounds.height}px`;
      pre.appendChild(pulse);
    }
    const badge = document.createElement('div');
    badge.className = 'doc-task-badge';
    badge.textContent = String(t.queue_pos);
    badge.style.top = `${bounds.top}px`;
    badge.style.left = `${paddingLeft}px`;
    pre.appendChild(badge);
  }
}

// ---- Doc agent highlight ----

export function setDocAgentHighlight(lineStart, lineEnd) {
  const pre = ensureDocPreRelative();
  if (!pre) return;
  pre.querySelectorAll('.doc-agent-highlight').forEach(el => el.remove());
  if (!lineStart || lineStart <= 0) return;
  const bounds = getDocLinePixelBounds(pre, lineStart, lineEnd);
  if (!bounds) return;
  const el = document.createElement('div');
  el.className = 'doc-agent-highlight';
  el.style.top = `${bounds.top}px`;
  el.style.height = `${bounds.height}px`;
  pre.appendChild(el);
}

// Split a paragraph of plain text into sentence spans.
// Each span: { start: charOffset, end: charOffset, text: string }
// Mirrors the heuristics in src/text.rs: ends_sentence + has_mid_sentence_boundary.
function splitParaIntoSentences(text) {
  const ABBREV = /\b(?:Mr|Mrs|Ms|Dr|Prof|Sr|Jr|vs|etc|Fig|Eq|Sec|al|e\.g|i\.e|cf|approx|est|dept|govt|univ|assoc|mfg|corp|inc|vol|no)\s*\.$/i;
  const out = [];
  let start = 0;

  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c !== "." && c !== "!" && c !== "?") continue;

    // Scan past closing quotes/parens on the same line
    let j = i + 1;
    while (j < text.length && /['")\]}\s]/.test(text[j]) && text[j] !== "\n") j++;

    const atEnd = j >= text.length;
    const atNewline = !atEnd && text[j] === "\n";
    const atUpper = !atEnd && !atNewline && /[A-Z"']/.test(text[j]);

    if (!atEnd && !atNewline && !atUpper) continue;

    // Skip known abbreviations (only relevant for trailing period)
    if (c === ".") {
      const before = text.slice(Math.max(0, i - 15), i + 1);
      if (ABBREV.test(before)) continue;
    }

    const seg = text.slice(start, j).trim();
    if (seg) out.push({ start, end: j, text: seg });

    // Advance past leading whitespace for the next sentence (not newlines)
    while (j < text.length && text[j] === " ") j++;
    start = j;
    i = j - 1;
  }

  const trailing = text.slice(start).trim();
  if (trailing) out.push({ start, end: text.length, text: trailing });
  return out.length > 0 ? out : [{ start: 0, end: text.length, text: text.trim() }];
}

export function getDocClickContext(preId) {
  const pre = document.getElementById(preId);
  if (!pre) return null;

  const selection = window.getSelection();
  if (!selection || selection.rangeCount === 0) return null;

  const range = selection.getRangeAt(0);
  if (!pre.contains(range.startContainer)) return null;

  // Walk text nodes to find absolute character offset of the caret.
  let caretOffset = 0;
  const walker = document.createTreeWalker(pre, NodeFilter.SHOW_TEXT);
  let node;
  while ((node = walker.nextNode())) {
    if (node === range.startContainer) {
      caretOffset += range.startOffset;
      break;
    }
    caretOffset += node.textContent.length;
  }

  const text = pre.textContent || "";
  const lines = text.split("\n");

  // Convert a char offset in `text` to 1-based { line, col }.
  function offsetToLineCol(off) {
    const before = text.slice(0, Math.min(off, text.length));
    const parts = before.split("\n");
    return { line: parts.length, col: parts[parts.length - 1].length + 1 };
  }

  // Find clicked line index (0-based).
  let charPos = 0;
  let clickedLineIdx = lines.length - 1;
  for (let i = 0; i < lines.length; i++) {
    if (caretOffset <= charPos + lines[i].length) {
      clickedLineIdx = i;
      break;
    }
    charPos += lines[i].length + 1;
  }

  const clickedLine = lines[clickedLineIdx] || "";

  // Markdown headings → return the heading line.
  if (/^#{1,6}\s/.test(clickedLine)) {
    return {
      line_start: clickedLineIdx + 1, col_start: 1,
      line_end: clickedLineIdx + 1, col_end: clickedLine.length + 1,
      display_text: clickedLine.trim(),
    };
  }

  // List items → return the item line (+ any indented continuation lines).
  if (/^[-*+]\s/.test(clickedLine) || /^\d+\.\s/.test(clickedLine)) {
    let itemEnd = clickedLineIdx;
    while (
      itemEnd + 1 < lines.length &&
      lines[itemEnd + 1].trim() !== "" &&
      !/^[-*+]\s/.test(lines[itemEnd + 1]) &&
      !/^\d+\.\s/.test(lines[itemEnd + 1]) &&
      !/^#{1,6}\s/.test(lines[itemEnd + 1])
    ) itemEnd++;
    const display = lines.slice(clickedLineIdx, itemEnd + 1).join("\n").trim();
    return {
      line_start: clickedLineIdx + 1, col_start: 1,
      line_end: itemEnd + 1, col_end: lines[itemEnd].length + 1,
      display_text: display,
    };
  }

  // Code fence → return the entire fence block.
  {
    let inFence = false;
    let fenceStart = -1;
    for (let i = 0; i < lines.length; i++) {
      if (/^```/.test(lines[i].trim())) {
        if (!inFence) {
          inFence = true;
          fenceStart = i;
        } else {
          if (clickedLineIdx >= fenceStart && clickedLineIdx <= i) {
            const display = lines.slice(fenceStart, i + 1).join("\n");
            return {
              line_start: fenceStart + 1, col_start: 1,
              line_end: i + 1, col_end: lines[i].length + 1,
              display_text: display,
            };
          }
          inFence = false;
          fenceStart = -1;
        }
      }
    }
  }

  // Find paragraph boundaries (blank-line delimited).
  let paraStart = clickedLineIdx;
  while (paraStart > 0 && lines[paraStart - 1].trim() !== "") paraStart--;
  let paraEnd = clickedLineIdx;
  while (paraEnd < lines.length - 1 && lines[paraEnd + 1].trim() !== "") paraEnd++;

  // Char offset of paragraph start in the full text.
  let paraCharOffset = 0;
  for (let i = 0; i < paraStart; i++) paraCharOffset += lines[i].length + 1;
  const paraText = lines.slice(paraStart, paraEnd + 1).join("\n");
  const caretInPara = caretOffset - paraCharOffset;

  // Split paragraph into sentences, find the one containing the caret.
  const sentences = splitParaIntoSentences(paraText);
  const found =
    sentences.find(s => caretInPara >= s.start && caretInPara < s.end) ??
    sentences[sentences.length - 1];

  if (!found || !found.text.trim()) {
    return {
      line_start: paraStart + 1, col_start: 1,
      line_end: paraEnd + 1, col_end: lines[paraEnd].length + 1,
      display_text: paraText.trim(),
    };
  }

  const startLC = offsetToLineCol(paraCharOffset + found.start);
  const endLC   = offsetToLineCol(paraCharOffset + found.end);
  return {
    line_start: startLC.line, col_start: startLC.col,
    line_end:   endLC.line,   col_end:   endLC.col,
    display_text: found.text.trim(),
  };
}

export function setAgentTaskIndicators(json) {
  const tasks = JSON.parse(json);
  agentTaskIndicatorState.length = 0;
  for (const t of tasks) agentTaskIndicatorState.push(t);
  applyAgentTaskIndicatorsAllPages();
}

export function createPdfObjectUrl(bytes) {
  const arr = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  const blob = new Blob([arr], { type: "application/pdf" });
  if (window.__pdfObjectUrl) {
    URL.revokeObjectURL(window.__pdfObjectUrl);
  }
  const url = URL.createObjectURL(blob);
  window.__pdfObjectUrl = url;
  return url;
}

function inferReadOrder(rawTokens, structOrdered, layoutOrdered) {
  if (structOrdered) {
    return { strategy: "struct-tree", canonicalTokens: structOrdered };
  }
  if (layoutOrdered.columns.length > 1) {
    return { strategy: "layout-columns", canonicalTokens: layoutOrdered.tokens };
  }
  return {
    strategy: "source-order",
    canonicalTokens: [...rawTokens].sort((a, b) => a.source_index - b.source_index),
  };
}

function addDebugColumnMarkers(pageWrap, columns, height) {
  if (!debugState.enabled || !columns || columns.length <= 1) return;

  for (const col of columns) {
    if (!Number.isFinite(col.minX) || !Number.isFinite(col.maxX)) continue;
    const marker = document.createElement("div");
    marker.className = "debug-column-marker";
    marker.style.left = `${col.minX}px`;
    marker.style.width = `${Math.max(1, col.maxX - col.minX)}px`;
    marker.style.height = `${height}px`;
    marker.textContent = `col ${col.id}`;
    pageWrap.appendChild(marker);
  }
}

function reapplyHighlights() {
  for (const [page, tokenIndexes] of highlightState.entries()) {
    setHighlightedTokenIndexes(page, tokenIndexes);
  }
  for (const [page, tokenIndexes] of agentHighlightState.entries()) {
    setAgentHighlightedTokenIndexes(page, tokenIndexes);
  }
  applyLinkPdfCharHighlightsAllPages();
  applyAgentTaskIndicatorsAllPages();
  for (const [page] of linkHighlightStateByPage.entries()) {
    applyLinkHighlightsToPage(page);
  }
}

async function renderPdfInternal(url, rootId, onClick, preserveHighlights) {
  const renderToken = ++activeRenderToken;
  const root = document.getElementById(rootId);
  if (!root) throw new Error(`Missing root element #${rootId}`);

  root.innerHTML = "";
  root.classList.toggle("debug-enabled", debugState.enabled);
  if (!preserveHighlights) {
    highlightState.clear();
    agentHighlightState.clear();
  }

  await ensurePdfJsLoaded();
  window.pdfjsLib.GlobalWorkerOptions.workerSrc = PDFJS_WORKER_CDN;

  const pdf = await window.pdfjsLib.getDocument(url).promise;
  if (renderToken !== activeRenderToken) return;
  const dpr = Math.max(1, window.devicePixelRatio || 1);
  const rasterScale = dpr;
  artifactState.docId = safeDocIdFromUrl(url);
  artifactState.text = "";
  artifactState.index = [];

  for (let pageNum = 1; pageNum <= pdf.numPages; pageNum += 1) {
    if (renderToken !== activeRenderToken) return;
    const page = await pdf.getPage(pageNum);
    if (renderToken !== activeRenderToken) return;
    const viewport = page.getViewport({ scale: 1.4 });

    const pageWrap = document.createElement("div");
    pageWrap.className = "pdf-page";
    pageWrap.style.width = `${viewport.width}px`;
    pageWrap.style.height = `${viewport.height}px`;

    const canvas = document.createElement("canvas");
    canvas.width = Math.floor(viewport.width * rasterScale);
    canvas.height = Math.floor(viewport.height * rasterScale);
    canvas.style.width = `${viewport.width}px`;
    canvas.style.height = `${viewport.height}px`;

    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("Failed to get 2d canvas context");
    const renderContext = rasterScale === 1
      ? { canvasContext: ctx, viewport }
      : { canvasContext: ctx, viewport, transform: [rasterScale, 0, 0, rasterScale, 0, 0] };
    await page.render(renderContext).promise;
    if (renderToken !== activeRenderToken) return;

    const content = await page.getTextContent();
    if (renderToken !== activeRenderToken) return;
    const rawTokens = toRawTokens(content.items, viewport, pageNum);

    const structOrdered = await deriveStructOrder(page, rawTokens);
    if (renderToken !== activeRenderToken) return;
    const layoutOrdered = buildLayoutOrderedTokens(rawTokens);
    const order = inferReadOrder(rawTokens, structOrdered, layoutOrdered);
    const canonicalTokens = order.canonicalTokens;

    const sourceToTokenIndex = new Map();
    canonicalTokens.forEach((token, tokenIndex) => {
      sourceToTokenIndex.set(token.source_index, tokenIndex);
    });

    const tokensForPayload = tokenPayload(canonicalTokens);
    const pageText = buildPageTextAndRanges(canonicalTokens);
    const pagePrefix = artifactState.text.length === 0 ? `=== Page ${pageNum} ===\n\n` : `\n\n=== Page ${pageNum} ===\n\n`;
    const pageBase = artifactState.text.length + pagePrefix.length;
    artifactState.text += pagePrefix + pageText.text;
    const charBoxes = [];
    for (let i = 0; i < canonicalTokens.length; i += 1) {
      const range = pageText.ranges[i] || { start: 0, end: 0 };
      const tokenText = (canonicalTokens[i].text || "").trim();
      if (tokenText.length > 0) {
        const perChar = canonicalTokens[i].width / tokenText.length;
        for (let c = 0; c < tokenText.length; c += 1) {
          const charStart = pageBase + range.start + c;
          const charEnd = charStart + 1;
          charBoxes.push({
            start: charStart,
            end: charEnd,
            x: canonicalTokens[i].x + perChar * c,
            y: canonicalTokens[i].y,
            width: perChar,
            height: canonicalTokens[i].height,
          });
        }
      }
      tokensForPayload[i].char_start = range.start;
      tokensForPayload[i].char_end = range.end;
      artifactState.index.push({
        page: pageNum,
        token_index: i,
        token_id: canonicalTokens[i].id,
        char_start: pageBase + range.start,
        char_end: pageBase + range.end,
      });
    }
    charBoxesByPage.set(pageNum, charBoxes);

    const textLayer = document.createElement("div");
    textLayer.className = "textLayer";

    for (const token of rawTokens) {
      const tokenIndex = sourceToTokenIndex.get(token.source_index);
      const colId = layoutOrdered.columnBySource.get(token.source_index) ?? 0;
      const lineId = layoutOrdered.lineBySource.get(token.source_index) ?? 0;

      const span = document.createElement("span");
      span.className = "text-span";
      span.dataset.id = token.id;
      span.dataset.page = String(pageNum);
      span.dataset.tokenIndex = String(tokenIndex);
      span.dataset.col = String(colId);
      span.dataset.line = String(lineId);
      span.dataset.source = String(token.source_index);
      span.dataset.debug = `t${tokenIndex} c${colId} l${lineId}`;
      span.textContent = token.text;
      span.style.left = `${token.x}px`;
      span.style.top = `${token.y}px`;
      span.style.width = `${token.width}px`;
      span.style.height = `${token.height}px`;
      span.title = `token=${tokenIndex} source=${token.source_index} col=${colId} line=${lineId}`;

      span.addEventListener("click", () => {
        const clickedTokenIndex = Number(span.dataset.tokenIndex);
        if (!Number.isFinite(clickedTokenIndex)) return;

        onClick({
          page: pageNum,
          clicked_token_index: clickedTokenIndex,
          tokens: tokensForPayload,
        });
      });

      textLayer.appendChild(span);
    }

    const strategyBadge = document.createElement("div");
    strategyBadge.className = "debug-strategy";
    strategyBadge.textContent = `order: ${order.strategy} | cols: ${layoutOrdered.columns.length}`;

    pageWrap.appendChild(canvas);
    pageWrap.appendChild(textLayer);
    pageWrap.appendChild(strategyBadge);
    addDebugColumnMarkers(pageWrap, layoutOrdered.columns, viewport.height);
    root.appendChild(pageWrap);
  }
  if (renderToken !== activeRenderToken) return;
  reapplyHighlights();
}

export async function renderPdf(url, rootId, onClick) {
  await renderPdfInternal(url, rootId, onClick, false);
}

export function setHighlightedTokenIndexes(page, tokenIndexes) {
  const indexes = Array.isArray(tokenIndexes) ? tokenIndexes : [];
  highlightState.set(page, indexes);
  const wanted = new Set(indexes);
  const root = document.querySelector(`#pdf-root .pdf-page:nth-child(${page}) .textLayer`);
  if (!root) return;

  root.querySelectorAll(".text-span").forEach((el) => {
    const tokenIndex = Number(el.dataset.tokenIndex);
    if (wanted.has(tokenIndex)) {
      el.classList.add("highlighted");
    } else {
      el.classList.remove("highlighted");
    }
  });
}

export function setAgentHighlightedTokenIndexes(page, tokenIndexes) {
  const indexes = Array.isArray(tokenIndexes) ? tokenIndexes : [];
  agentHighlightState.set(page, indexes);
  const wanted = new Set(indexes);
  const root = document.querySelector(`#pdf-root .pdf-page:nth-child(${page}) .textLayer`);
  if (!root) return;

  const charRanges = agentCharHighlightState.get(page);
  if (charRanges && charRanges.length > 0) {
    root.querySelectorAll(".text-span").forEach((el) => {
      el.classList.remove("agent-highlighted");
    });
    renderCharHighlights(page, charRanges, "char-highlight agent-char-highlight");
    return;
  }

  renderCharHighlights(page, [], "char-highlight agent-char-highlight");

  root.querySelectorAll(".text-span").forEach((el) => {
    const tokenIndex = Number(el.dataset.tokenIndex);
    if (wanted.has(tokenIndex)) {
      el.classList.add("agent-highlighted");
    } else {
      el.classList.remove("agent-highlighted");
    }
  });
}

export function setLinkTokenHighlights(page, highlightsJson) {
  const highlights = JSON.parse(highlightsJson);
  linkHighlightStateByPage.set(Number(page), highlights);
  applyLinkHighlightsToPage(Number(page));
}

export function clearLinkHighlights() {
  linkPdfCharState.length = 0;
  document.querySelectorAll('#pdf-root .linkCharLayer').forEach(el => { el.innerHTML = ""; });
  linkHighlightStateByPage.clear();
  document.querySelectorAll('#pdf-root .text-span.link-highlighted').forEach(el => {
    el.classList.remove('link-highlighted');
    el.style.removeProperty('--link-bg');
    delete el.dataset.linkIds;
  });
}

function applyLinkHighlightsToPage(page) {
  const root = document.querySelector(`#pdf-root .pdf-page:nth-child(${page}) .textLayer`);
  if (!root) return;
  root.querySelectorAll('.text-span').forEach(el => {
    el.classList.remove('link-highlighted');
    el.style.removeProperty('--link-bg');
    delete el.dataset.linkIds;
  });
  const highlights = linkHighlightStateByPage.get(page) || [];
  for (const h of highlights) {
    const wanted = new Set(h.token_indexes);
    root.querySelectorAll('.text-span').forEach(el => {
      if (wanted.has(Number(el.dataset.tokenIndex))) {
        el.classList.add('link-highlighted');
        el.style.setProperty('--link-bg', colorWithAlpha(h.color, 0.45));
        const existing = el.dataset.linkIds ? JSON.parse(el.dataset.linkIds) : [];
        if (!existing.includes(h.link_id)) existing.push(h.link_id);
        el.dataset.linkIds = JSON.stringify(existing);
      }
    });
  }
}

export function applyCodeLinkHighlights(highlightsJson) {
  clearCodeLinkHighlightsInternal();
  const highlights = JSON.parse(highlightsJson);
  const codeEl = document.getElementById('source-code-block');
  if (!codeEl) return;
  const pre = codeEl.parentElement;
  if (!pre) return;
  if (getComputedStyle(pre).position === 'static') {
    pre.style.position = 'relative';
  }
  const lineHeight = parseFloat(getComputedStyle(codeEl).lineHeight) || 17.4;
  const paddingTop = parseFloat(getComputedStyle(codeEl).paddingTop) || 0;
  for (const h of highlights) {
    const overlay = document.createElement('div');
    overlay.className = 'code-link-highlight';
    overlay.dataset.linkId = String(h.link_id);
    overlay.style.backgroundColor = colorWithAlpha(h.color, 0.18);
    overlay.style.borderLeft = `3px solid ${h.color}`;
    overlay.style.top = `${paddingTop + (h.line_start - 1) * lineHeight}px`;
    overlay.style.height = `${(h.line_end - h.line_start + 1) * lineHeight}px`;
    pre.appendChild(overlay);
  }
}

function clearCodeLinkHighlightsInternal() {
  document.querySelectorAll('.code-link-highlight').forEach(el => el.remove());
}

export function clearCodeLinkHighlights() {
  clearCodeLinkHighlightsInternal();
}

export function getLinkAnchorRects() {
  const workspace = document.getElementById('workspace');
  if (!workspace) return '[]';
  const workRect = workspace.getBoundingClientRect();

  // byLink: link_id → { pdf: [], doc: [], code: null, isTree: bool, filename: str }
  const byLink = new Map();
  function getOrCreate(linkId) {
    if (!byLink.has(linkId)) byLink.set(linkId, { pdf: [], doc: [], code: null, isTree: false, filename: '' });
    return byLink.get(linkId);
  }

  document.querySelectorAll('#pdf-root .link-char-anchor').forEach(el => {
    const linkId = Number(el.dataset.linkId);
    if (!linkId) return;
    const r = el.getBoundingClientRect();
    getOrCreate(linkId).pdf.push({
      x: r.left - workRect.left, y: r.top - workRect.top,
      right: r.right - workRect.left, bottom: r.bottom - workRect.top,
    });
  });

  document.querySelectorAll('.doc-link-highlight').forEach(el => {
    const linkId = Number(el.dataset.linkId);
    if (!linkId) return;
    const r = el.getBoundingClientRect();
    getOrCreate(linkId).doc.push({
      x: r.left - workRect.left, y: r.top - workRect.top,
      right: r.right - workRect.left, bottom: r.bottom - workRect.top,
    });
  });

  document.querySelectorAll('.code-link-highlight').forEach(el => {
    const linkId = Number(el.dataset.linkId);
    if (!linkId) return;
    const r = el.getBoundingClientRect();
    getOrCreate(linkId).code = {
      x: r.left - workRect.left, y: r.top - workRect.top,
      right: r.right - workRect.left, bottom: r.bottom - workRect.top,
    };
  });

  document.querySelectorAll('.file-entry[data-link-ids]').forEach(el => {
    let ids;
    try { ids = JSON.parse(el.dataset.linkIds); } catch { return; }
    if (!ids.length) return;
    const r = el.getBoundingClientRect();
    const filename = el.dataset.relPath || el.childNodes[0]?.textContent?.trim() || '';
    for (const linkId of ids) {
      const entry = getOrCreate(linkId);
      if (!entry.code) {
        entry.code = {
          x: r.left - workRect.left, y: r.top - workRect.top,
          right: r.right - workRect.left, bottom: r.bottom - workRect.top,
        };
        entry.isTree = true;
        entry.filename = filename;
      }
    }
  });

  const codePanel = document.getElementById('code-view');
  const codePanelRect = codePanel ? codePanel.getBoundingClientRect() : null;
  const panelTop = codePanelRect ? codePanelRect.top - workRect.top : 0;
  const panelBottom = codePanelRect ? codePanelRect.bottom - workRect.top : workRect.height;
  const workH = workRect.height;

  const out = [];
  for (const [linkId, entry] of byLink.entries()) {
    if (!entry.code) continue;
    const cr = entry.code;
    let codeY = (cr.y + cr.bottom) / 2;
    const codeX = cr.x;
    if (!entry.isTree && codePanelRect) {
      codeY = Math.max(panelTop + 4, Math.min(panelBottom - 4, codeY));
    }
    const codeVisible = codeY > panelTop && codeY < panelBottom;

    if (entry.pdf.length > 0) {
      const visiblePdf = entry.pdf.filter(r => r.bottom > 0 && r.y < workH);
      if (visiblePdf.length > 0) {
        const pdfMinY = Math.min(...visiblePdf.map(r => r.y));
        const pdfMaxY = Math.max(...visiblePdf.map(r => r.bottom));
        const pdfX = Math.max(...visiblePdf.map(r => r.right));
        const pdfY = (pdfMinY + pdfMaxY) / 2;
        out.push({ link_id: linkId, pdf_x: pdfX, pdf_y: pdfY, code_x: codeX, code_y: codeY, pdf_visible: true, code_visible: codeVisible, is_tree: entry.isTree || false, filename: entry.filename || '', origin_kind: 'paper' });
      }
    }

    if (entry.doc.length > 0) {
      const visibleDoc = entry.doc.filter(r => r.bottom > 0 && r.y < workH);
      if (visibleDoc.length > 0) {
        const docMinY = Math.min(...visibleDoc.map(r => r.y));
        const docMaxY = Math.max(...visibleDoc.map(r => r.bottom));
        const docX = Math.max(...visibleDoc.map(r => r.right));
        const docY = (docMinY + docMaxY) / 2;
        out.push({ link_id: linkId, pdf_x: docX, pdf_y: docY, code_x: codeX, code_y: codeY, pdf_visible: true, code_visible: codeVisible, is_tree: entry.isTree || false, filename: entry.filename || '', origin_kind: 'doc' });
      }
    }
  }
  return JSON.stringify(out);
}

export function setupSplineTooltip(overlayId, tooltipId) {
  const overlay = document.getElementById(overlayId);
  const tooltip = document.getElementById(tooltipId);
  if (!overlay || !tooltip) return;

  let activeGroup = null;

  function highlightPdfAnchors(linkIds, on) {
    if (!Array.isArray(linkIds) || linkIds.length === 0) return;
    const pdfRoot = document.getElementById('pdf-root');
    for (const id of linkIds) {
      pdfRoot?.querySelectorAll(`.link-char-highlight[data-link-id="${id}"]`).forEach(el => {
        el.classList.toggle('spline-hover', on);
      });
    }
  }

  function highlightDocAnchors(linkIds, on) {
    if (!Array.isArray(linkIds) || linkIds.length === 0) return;
    for (const id of linkIds) {
      document.querySelectorAll(`.doc-link-highlight[data-link-id="${id}"]`).forEach(el => {
        el.classList.toggle('spline-hover', on);
      });
    }
  }

  function dispatchAnchorHighlight(g, linkIds, on) {
    const kind = g?.dataset?.originKind || 'paper';
    if (kind === 'doc') {
      highlightDocAnchors(linkIds, on);
    } else {
      highlightPdfAnchors(linkIds, on);
    }
  }

  function highlightGroup(g, on) {
    if (!g) return;
    const visPath = g.querySelector('path');
    if (!visPath) return;
    if (on) {
      visPath.dataset.baseW = visPath.getAttribute('stroke-width');
      visPath.dataset.baseOp = visPath.getAttribute('opacity') || '0.75';
      visPath.setAttribute('stroke-width', String(parseFloat(visPath.dataset.baseW) * 2));
      visPath.setAttribute('opacity', '1');
    } else {
      if (visPath.dataset.baseW) visPath.setAttribute('stroke-width', visPath.dataset.baseW);
      if (visPath.dataset.baseOp) visPath.setAttribute('opacity', visPath.dataset.baseOp);
    }
  }

  function scrollIntoContainer(container, target, align = 'center') {
    if (!container || !target) return;
    const cr = container.getBoundingClientRect();
    const tr = target.getBoundingClientRect();
    const pad = 10;
    let delta;
    if (align === 'start') {
      delta = (tr.top - cr.top) - pad;
    } else if (align === 'end') {
      delta = (tr.bottom - cr.bottom) + pad;
    } else {
      delta = (tr.top + tr.height / 2) - (cr.top + cr.height / 2);
    }
    container.scrollTop += delta;
  }

  function isElementVisibleInContainer(container, target) {
    if (!container || !target) return false;
    const cr = container.getBoundingClientRect();
    const tr = target.getBoundingClientRect();
    // Treat partially visible as visible to avoid jumpy behavior.
    return tr.bottom >= cr.top + 4 && tr.top <= cr.bottom - 4;
  }

  function alignFromTargetPosition(container, target, fallback = 'center') {
    if (!container || !target) return fallback;
    const cr = container.getBoundingClientRect();
    const tr = target.getBoundingClientRect();
    // If any part starts above or ends below the viewport, snap to that edge
    // instead of centering. This keeps top/bottom targets predictable.
    if (tr.top < cr.top + 4) return 'start';
    if (tr.bottom > cr.bottom - 4) return 'end';
    return fallback;
  }

  function findFileEntryForLinkId(linkId) {
    const entries = document.querySelectorAll('.file-entry[data-link-ids]');
    for (const el of entries) {
      try {
        const ids = JSON.parse(el.dataset.linkIds || '[]');
        if (Array.isArray(ids) && ids.includes(linkId)) return el;
      } catch (_) {}
    }
    return null;
  }

  function preferredAlignForGroup(g) {
    const overlayRect = overlay.getBoundingClientRect();
    const y = Number(g?.dataset?.pdfY);
    if (!Number.isFinite(y) || overlayRect.height <= 0) return 'center';
    const ratio = y / overlayRect.height;
    if (ratio <= 0.2) return 'start';
    if (ratio >= 0.8) return 'end';
    return 'center';
  }

  function scrollToCodeTargetByIds(linkIds, align = 'center') {
    if (!Array.isArray(linkIds) || linkIds.length === 0) return;
    const codeView = document.getElementById('code-view');
    const firstOverlay = linkIds
      .map((id) => document.querySelector(`.code-link-highlight[data-link-id="${id}"]`))
      .find(Boolean);
    if (firstOverlay && codeView) {
      if (isElementVisibleInContainer(codeView, firstOverlay)) {
        return;
      }
      scrollIntoContainer(codeView, firstOverlay, alignFromTargetPosition(codeView, firstOverlay, align));
      return;
    }

    // If the overlay isn't in the current file, reveal via file tree entry.
    const fileTree = document.querySelector('.file-tree');
    const entry = linkIds.map((id) => findFileEntryForLinkId(id)).find(Boolean);
    if (!entry) return;
    if (fileTree) scrollIntoContainer(fileTree, entry);

    const wasActive = entry.classList.contains('active');
    if (!wasActive) {
      entry.click();
    }

    // Wait for async file load + highlight render, then scroll code view.
    let attempts = 0;
    const maxAttempts = 25;
    const timer = window.setInterval(() => {
      attempts += 1;
      const overlay = linkIds
        .map((id) => document.querySelector(`.code-link-highlight[data-link-id="${id}"]`))
        .find(Boolean);
      const codeViewNow = document.getElementById('code-view');
      if (overlay && codeViewNow) {
        if (isElementVisibleInContainer(codeViewNow, overlay)) {
          window.clearInterval(timer);
          return;
        }
        scrollIntoContainer(codeViewNow, overlay, alignFromTargetPosition(codeViewNow, overlay, align));
        window.clearInterval(timer);
        return;
      }
      if (attempts >= maxAttempts) {
        window.clearInterval(timer);
      }
    }, 100);
  }

  overlay.addEventListener('mouseover', (e) => {
    const g = e.target.closest?.('g[data-links-json]');
    if (g === activeGroup) return;
    if (activeGroup) {
      highlightGroup(activeGroup, false);
      const prevLinks = (() => { try { return JSON.parse(activeGroup.dataset.linksJson || '[]'); } catch { return []; } })();
      dispatchAnchorHighlight(activeGroup, prevLinks.map(l => l.id).filter(Boolean), false);
    }
    activeGroup = g;
    if (!g) { tooltip.style.display = 'none'; return; }
    highlightGroup(g, true);

    const isTree = g.dataset.isTree === 'true';
    const matchState = g.dataset.matchState || '';
    const filename = g.dataset.filename || '';
    let links;
    try { links = JSON.parse(g.dataset.linksJson || '[]'); } catch { links = []; }

    let html = '';
    if (isTree) {
      const name = filename.split('/').pop() || filename;
      const stateLabel = matchState === 'match'
        ? 'all match'
        : (matchState === 'no_match' ? 'all no match' : 'mixed');
      html += `<p class="tt-filename">${name} — ${links.length} link${links.length !== 1 ? 's' : ''} · ${stateLabel}</p>`;
      for (const l of links) {
        const cls = l.matches ? 'tt-yes' : 'tt-no';
        const sym = l.matches ? '✓' : '✗';
        html += `<p><span class="tt-match ${cls}">${sym}</span>${l.note ? ' ' + l.note : ''}</p>`;
      }
    } else {
      const l = links[0] || {};
      const cls = l.matches ? 'tt-yes' : 'tt-no';
      html += `<span class="tt-match ${cls}">${l.matches ? '✓ matches' : '✗ no match'}</span>`;
      if (l.note) html += `<p>${l.note}</p>`;
    }
    tooltip.innerHTML = html;
    tooltip.style.display = 'block';
    dispatchAnchorHighlight(g, links.map(l => l.id).filter(Boolean), true);
  });

  overlay.addEventListener('mousemove', (e) => {
    if (!activeGroup) return;
    const overlayRect = overlay.getBoundingClientRect();
    let x = e.clientX - overlayRect.left + 14;
    let y = e.clientY - overlayRect.top + 14;
    const tw = tooltip.offsetWidth || 220;
    const th = tooltip.offsetHeight || 60;
    if (x + tw > overlayRect.width - 8) x = e.clientX - overlayRect.left - tw - 8;
    if (y + th > overlayRect.height - 8) y = e.clientY - overlayRect.top - th - 8;
    tooltip.style.left = x + 'px';
    tooltip.style.top = y + 'px';
  });

  overlay.addEventListener('mouseout', (e) => {
    const to = e.relatedTarget?.closest?.('g[data-links-json]');
    if (to !== activeGroup) {
      highlightGroup(activeGroup, false);
      const prevLinks = (() => { try { return JSON.parse(activeGroup?.dataset.linksJson || '[]'); } catch { return []; } })();
      dispatchAnchorHighlight(activeGroup, prevLinks.map(l => l.id).filter(Boolean), false);
      activeGroup = null;
      tooltip.style.display = 'none';
    }
  });

  overlay.addEventListener('click', (e) => {
    const g = e.target.closest?.('g[data-links-json]');
    if (!g) return;
    let links;
    try { links = JSON.parse(g.dataset.linksJson || '[]'); } catch { links = []; }
    const linkIds = (Array.isArray(links) ? links : [])
      .map((l) => Number(l.id))
      .filter((id) => Number.isFinite(id) && id > 0);
    if (linkIds.length === 0) return;
    e.preventDefault();
    scrollToCodeTargetByIds(linkIds, preferredAlignForGroup(g));
  });
}

export async function mockAgentCall(taskType, instruction, selectedText, lineStart, colStart, lineEnd, colEnd) {
  const delay = 700 + Math.floor(Math.random() * 1300);
  await new Promise((resolve) => window.setTimeout(resolve, delay));

  const normalized = (selectedText || "")
    .replace(/-\s+/g, "")
    .replace(/\s+/g, " ")
    .trim();

  if (taskType === "link_discovery") {
    return {
      task_type: taskType,
      delay_ms: delay,
      note: instruction ? "Mocked link candidates from current selection." : "Instruction missing.",
      output: {
        links: [
          { kind: "paper", target: `lines ${lineStart}-${lineEnd}`, confidence: 0.91 },
          { kind: "documentation", target: "README.md", confidence: 0.77 },
          { kind: "code", target: "fs/dfs/internal.h", confidence: 0.71 },
        ],
      },
    };
  }

  return {
    task_type: "sentence_extraction",
    delay_ms: delay,
    note: instruction ? "Used current selection instruction." : "Instruction missing.",
    output: {
      display_sentence: normalized,
      line_start: lineStart,
      col_start: colStart,
      line_end: lineEnd,
      col_end: colEnd,
    },
  };
}
