pub const APP_CSS: &str = r#"
  .viewer {
    max-width: 1560px;
    margin: 2rem auto;
    font-family: ui-sans-serif, system-ui, sans-serif;
  }
  .toolbar {
    display: flex;
    gap: 0.75rem;
    margin-bottom: 1rem;
    align-items: center;
  }
  .toolbar button { cursor: pointer; }
  .tab-bar {
    display: flex;
    gap: 0.35rem;
    margin-bottom: 0.5rem;
  }
  .tab-btn {
    border: 1px solid #cfd3d8;
    background: #f8fafc;
    border-radius: 6px;
    padding: 0.22rem 0.55rem;
    font-size: 12px;
    cursor: pointer;
  }
  .tab-btn.active {
    background: #dbeafe;
    border-color: #93c5fd;
    color: #1e3a8a;
  }
  #pdf-root {
    border: 1px solid #ddd;
    padding: 1rem;
    background: #f9f9f9;
    min-height: 0;
    overflow: auto;
    flex: 1;
  }
  .workspace {
    display: grid;
    grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr);
    grid-template-areas:
      "pdf code"
      "prompt prompt";
    gap: 1rem;
    align-items: stretch;
    position: relative;
  }
  .panel {
    background: #fff;
    border: 1px solid #ddd;
    border-radius: 8px;
    padding: 0.75rem;
    min-height: 0;
  }
  .panel h3 {
    margin: 0 0 0.5rem 0;
    font-size: 0.95rem;
  }
  .panel-pdf {
    grid-area: pdf;
    display: flex;
    flex-direction: column;
    height: 78vh;
  }
  .panel-code {
    grid-area: code;
    display: flex;
    flex-direction: column;
    height: 78vh;
  }
  .panel-prompt {
    grid-area: prompt;
  }
  .prompt-view {
    min-height: 16vh;
    max-height: 24vh;
    overflow: auto;
    border: 1px solid #cfd3d8;
    border-radius: 6px;
    background: #fcfcfd;
    margin: 0;
    padding: 0.75rem;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 12px;
    line-height: 1.45;
    white-space: pre-wrap;
  }
  .code-view {
    width: 100%;
    min-height: 0;
    height: 100%;
    box-sizing: border-box;
    border: 1px solid #cfd3d8;
    border-radius: 6px;
    margin: 0;
    overflow: auto;
    background: #fcfcfd;
  }
  .code-view code {
    display: block;
    min-height: 100%;
    padding: 0.75rem;
    font-size: 12px;
    line-height: 1.45;
  }
  .doc-layout {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(170px, 220px) minmax(0, 1fr);
    gap: 0.5rem;
    align-items: stretch;
  }
  .doc-view {
    border: 1px solid #cfd3d8;
    border-radius: 6px;
    background: #fcfcfd;
    margin: 0;
    padding: 0.75rem;
    min-height: 0;
    height: 100%;
    overflow: auto;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 12px;
    line-height: 1.45;
    white-space: pre-wrap;
    cursor: pointer;
  }
  .doc-link-highlight {
    position: absolute;
    left: 0; right: 0;
    pointer-events: none;
    transition: filter 0.12s;
  }
  .doc-link-highlight.spline-hover {
    filter: brightness(1.5) saturate(1.3);
  }
  .doc-task-pulse {
    position: absolute;
    left: 0; right: 0;
    background: rgba(251, 191, 36, 0.18);
    animation: agent-task-pulse 1.4s ease-in-out infinite;
    pointer-events: none;
    z-index: 2;
  }
  .doc-task-badge {
    position: absolute;
    width: 15px; height: 15px;
    border-radius: 50%;
    background: #6366f1;
    color: white;
    font-size: 9px; font-weight: 700;
    display: flex; align-items: center; justify-content: center;
    pointer-events: none;
    z-index: 3;
    transform: translate(-100%, 0);
  }
  .doc-agent-highlight {
    position: absolute;
    left: 0; right: 0;
    background: rgba(251, 191, 36, 0.25);
    border-left: 3px solid #f59e0b;
    pointer-events: none;
    z-index: 2;
  }
  .hidden-pane { display: none; }
  .code-layout {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(170px, 220px) minmax(0, 1fr);
    gap: 0.5rem;
    align-items: stretch;
  }
  .file-tree {
    border: 1px solid #cfd3d8;
    border-radius: 6px;
    background: #fff;
    height: 100%;
    overflow: auto;
    padding: 0.35rem;
  }
  .dir-entry {
    display: block;
    width: 100%;
    text-align: left;
    border: 0;
    background: transparent;
    padding: 0.2rem 0.35rem;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 11px;
    color: #374151;
    white-space: nowrap;
    border-radius: 4px;
    cursor: pointer;
  }
  .dir-entry:hover { background: #f3f4f6; }
  .file-entry {
    display: block;
    width: 100%;
    text-align: left;
    border: 0;
    background: transparent;
    padding: 0.2rem 0.35rem;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 11px;
    cursor: pointer;
    border-radius: 4px;
  }
  .file-entry:hover { background: #eef2ff; }
  .file-entry.active { background: #dbeafe; color: #1e3a8a; }
  @media (max-width: 1024px) {
    .workspace {
      grid-template-columns: 1fr;
      grid-template-areas:
        "pdf"
        "code"
        "prompt";
    }
    .panel-pdf,
    .panel-code {
      height: 52vh;
    }
    .code-layout {
      grid-template-columns: minmax(140px, 180px) minmax(0, 1fr);
    }
    .doc-layout {
      grid-template-columns: minmax(140px, 180px) minmax(0, 1fr);
    }
    .prompt-view {
      min-height: 22vh;
      max-height: 32vh;
    }
    .agent-content {
      grid-template-columns: 1fr;
    }
    .agent-list {
      max-height: 42vh;
    }
    .agent-detail {
      min-height: 36vh;
    }
  }
  .pdf-page {
    position: relative;
    margin-bottom: 1rem;
    background: white;
    box-shadow: 0 1px 6px rgba(0,0,0,0.08);
  }
  .textLayer {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    color: transparent;
    line-height: 1;
    transform-origin: 0 0;
  }
  .textLayer .text-span {
    position: absolute;
    white-space: pre;
    cursor: pointer;
  }
  .textLayer .text-span.highlighted {
    background: rgba(255, 234, 96, 0.65);
    color: transparent;
  }
  .textLayer .text-span.agent-highlighted {
    background: rgba(93, 224, 255, 0.5);
    box-shadow: inset 0 0 0 1px rgba(14, 116, 144, 0.9);
    color: transparent;
  }
  .charLayer {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    pointer-events: none;
  }
  .char-highlight {
    position: absolute;
    background: rgba(255, 234, 96, 0.6);
  }
  .char-highlight.agent-char-highlight {
    background: rgba(93, 224, 255, 0.45);
  }
  .linkCharLayer {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    pointer-events: none;
  }
  .link-char-highlight {
    position: absolute;
    background: rgba(96, 165, 250, 0.35);
  }
  .link-char-anchor {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .link-char-highlight.spline-hover {
    filter: brightness(1.6) saturate(1.4);
  }
  .debug-section-title {
    font-size: 12px;
    margin: 0.5rem 0 0.35rem 0;
    color: #334155;
  }
  .request-list {
    max-height: 36vh;
    overflow: auto;
    border: 1px solid #cfd3d8;
    border-radius: 6px;
    background: #fff;
    padding: 0.4rem;
  }
  .request-item {
    border: 1px solid #dbe2ea;
    border-radius: 6px;
    margin-bottom: 0.45rem;
    background: #f8fafc;
  }
  .request-meta {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    margin-left: auto;
    color: #64748b;
  }
  .viz-bars {
    display: flex;
    gap: 0.35rem;
    margin-top: 0.4rem;
  }
  .viz-bar {
    height: 8px;
    border-radius: 999px;
    background: linear-gradient(90deg, #38bdf8, #0ea5e9);
    min-width: 6px;
  }
  .task-select {
    border: 1px solid #cfd3d8;
    border-radius: 6px;
    padding: 0.25rem 0.45rem;
    font-size: 12px;
    background: #fff;
  }
  .request-item:last-child { margin-bottom: 0; }
  .request-head {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    width: 100%;
    border: 0;
    background: transparent;
    text-align: left;
    cursor: pointer;
    padding: 0.35rem 0.45rem;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 11px;
  }
  .status-badge {
    padding: 0.05rem 0.35rem;
    border-radius: 999px;
    font-size: 10px;
    font-weight: 600;
  }
  .status-pending { background: #fef3c7; color: #92400e; }
  .status-done { background: #dcfce7; color: #166534; }
  .status-failed { background: #fee2e2; color: #991b1b; }
  .request-body {
    border-top: 1px solid #e2e8f0;
    padding: 0.4rem;
  }
    .agent-chat {
      display: flex;
      flex-direction: column;
      gap: 0.75rem;
    }
    .agent-header {
      display: flex;
      justify-content: space-between;
      gap: 1rem;
      align-items: flex-start;
    }
    .agent-title h3 {
      margin: 0;
      font-size: 1rem;
    }
    .agent-title p {
      margin: 0.2rem 0 0;
      font-size: 12px;
      color: #64748b;
    }
    .agent-status {
      display: flex;
      gap: 0.4rem;
      align-items: center;
      flex-wrap: wrap;
      justify-content: flex-end;
    }
    .agent-badge {
      padding: 0.1rem 0.5rem;
      border-radius: 999px;
      font-size: 11px;
      font-weight: 600;
      background: #e2e8f0;
      color: #0f172a;
    }
    .badge-running { background: #fef3c7; color: #92400e; }
    .badge-done { background: #dcfce7; color: #166534; }
    .agent-status-text {
      font-size: 12px;
      color: #475569;
    }
    .agent-toolbar {
      display: flex;
      justify-content: space-between;
      align-items: center;
      gap: 0.75rem;
      flex-wrap: wrap;
      padding-bottom: 0.35rem;
      border-bottom: 1px solid #e2e8f0;
    }
    .agent-filters {
      display: flex;
      gap: 0.4rem;
      flex-wrap: wrap;
    }
    .agent-chip {
      border: 1px solid #cbd5f5;
      background: #f8fafc;
      color: #334155;
      border-radius: 999px;
      padding: 0.15rem 0.6rem;
      font-size: 11px;
      cursor: pointer;
    }
    .agent-chip.active {
      background: #e0e7ff;
      color: #1e3a8a;
      border-color: #a5b4fc;
    }
    .agent-actions {
      display: flex;
      gap: 0.35rem;
      flex-wrap: wrap;
    }
    .agent-btn {
      border: 1px solid transparent;
      background: #e0e7ff;
      color: #1e3a8a;
      border-radius: 999px;
      padding: 0.18rem 0.6rem;
      font-size: 11px;
      cursor: pointer;
    }
    .agent-btn.ghost {
      background: transparent;
      color: #475569;
      border-color: transparent;
    }
    .agent-content {
      display: grid;
      grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr);
      gap: 0.75rem;
      min-height: 40vh;
    }
    .agent-list {
      display: flex;
      flex-direction: column;
      gap: 0.6rem;
      max-height: 52vh;
      overflow: auto;
      padding: 0.2rem 0.1rem;
    }
    .agent-card {
      border-left: 3px solid #e2e8f0;
      border-bottom: 1px solid #e2e8f0;
      padding: 0.4rem 0.6rem 0.6rem;
      background: transparent;
      display: flex;
      flex-direction: column;
      gap: 0.35rem;
    }
    .agent-card-system { border-left-color: #93c5fd; }
    .agent-card-assistant { border-left-color: #67e8f9; }
    .agent-card-tool { border-left-color: #86efac; }
    .agent-card-error { border-left-color: #fca5a5; }
    .agent-card-header {
      display: grid;
      grid-template-columns: auto 1fr;
      gap: 0.4rem 0.6rem;
      align-items: center;
      font-size: 12px;
    }
    .agent-role {
      text-transform: uppercase;
      font-weight: 700;
      font-size: 10px;
      letter-spacing: 0.04em;
      color: #64748b;
      background: rgba(226, 232, 240, 0.6);
      padding: 0.1rem 0.4rem;
      border-radius: 999px;
    }
    .agent-card-title {
      font-weight: 600;
      color: #0f172a;
      font-size: 13px;
    }
    .agent-card-summary {
      grid-column: 2 / -1;
      color: #64748b;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 11px;
    }
    .agent-card-actions {
      display: flex;
      gap: 0.35rem;
      flex-wrap: wrap;
    }
    .tool-row {
      display: flex;
      align-items: center;
      gap: 0.5rem;
      padding: 0.15rem 0.5rem;
      border-radius: 4px;
      cursor: pointer;
      min-height: 20px;
      overflow: hidden;
    }
    .tool-row:hover { background: #f1f5f9; }
    .tool-row-tool-call {
      border-left: 2px solid #86efac;
      padding-left: 0.55rem;
    }
    .tool-row-tool-result {
      border-left: 2px solid #e2e8f0;
      padding-left: 0.55rem;
      margin-left: 1.1rem;
      margin-top: -0.05rem;
    }
    .tool-row-network {
      border-left: 2px solid #bfdbfe;
      padding-left: 0.55rem;
      opacity: 0.75;
    }
    .tool-row-network:hover { opacity: 1; }
    .network-arrow {
      font-size: 11px;
      font-weight: 700;
      color: #3b82f6;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      flex-shrink: 0;
    }
    .tool-name {
      font-size: 10px;
      font-weight: 700;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      color: #166534;
      background: #dcfce7;
      padding: 0.05rem 0.4rem;
      border-radius: 3px;
      flex-shrink: 0;
      white-space: nowrap;
    }
    .tool-cmd {
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 11px;
      color: #1e293b;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
      flex: 1;
      min-width: 0;
    }
    .tool-status {
      font-size: 11px;
      font-weight: 700;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      flex-shrink: 0;
    }
    .tool-ok  { color: #16a34a; }
    .tool-err { color: #dc2626; }
    .tool-output {
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 11px;
      color: #64748b;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
      flex: 1;
      min-width: 0;
    }
    .agent-separator {
      display: flex;
      align-items: center;
      gap: 0.6rem;
      color: #64748b;
      font-size: 11px;
      text-transform: uppercase;
      letter-spacing: 0.08em;
      padding: 0.4rem 0.2rem;
    }
    .agent-separator::before,
    .agent-separator::after {
      content: "";
      flex: 1;
      height: 1px;
      background: #e2e8f0;
    }
    .agent-detail {
      border-left: 1px solid #e2e8f0;
      padding: 0.2rem 0 0.2rem 0.8rem;
      min-height: 52vh;
      display: flex;
      flex-direction: column;
      gap: 0.5rem;
    }
    .agent-detail-header {
      display: flex;
      justify-content: space-between;
      align-items: center;
    }
    .agent-detail-title {
      font-weight: 600;
      color: #0f172a;
      font-size: 13px;
    }
    .agent-detail-body {
      border: 1px solid #e2e8f0;
      border-radius: 10px;
      background: #f8fafc;
      padding: 0.6rem;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 11px;
      white-space: pre-wrap;
      margin: 0;
      overflow: auto;
      flex: 1;
    }
    .agent-empty {
      text-align: center;
      color: #94a3b8;
      font-size: 12px;
      padding: 1rem 0.5rem;
    }
    .error-text {
        color: #b91c1c;
        font-weight: 600;
        font-size: 12px;
    }
    .shell-output-list {
        display: flex;
        flex-direction: column;
        gap: 0.4rem;
    }
    .shell-output {
        border: 1px solid #e2e8f0;
        border-radius: 6px;
        padding: 0.35rem;
        background: #f8fafc;
    }
    .log-list {
        max-height: 24vh;
        overflow: auto;
        border: 1px solid #cfd3d8;
        border-radius: 6px;
        background: #fff;
        padding: 0.4rem;
    }
    .log-entry {
        border: 1px solid #e5e7eb;
        border-radius: 6px;
        margin-bottom: 0.4rem;
        background: #f9fafb;
        padding: 0.35rem 0.45rem;
        font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
        font-size: 11px;
        white-space: pre-wrap;
    }
    .log-entry:last-child { margin-bottom: 0; }
  .debug-strategy {
    position: absolute;
    top: 6px;
    left: 6px;
    background: rgba(15, 23, 42, 0.9);
    color: #f8fafc;
    font-size: 11px;
    padding: 3px 6px;
    border-radius: 4px;
    z-index: 5;
    display: none;
  }
  #pdf-root.debug-enabled .debug-strategy {
    display: block;
  }
  .debug-column-marker {
    position: absolute;
    top: 0;
    border: 1px dashed rgba(14, 116, 144, 0.65);
    background: rgba(103, 232, 249, 0.08);
    color: #155e75;
    font-size: 10px;
    z-index: 3;
    pointer-events: none;
    display: none;
  }
  #pdf-root.debug-enabled .debug-column-marker {
    display: block;
  }
  #pdf-root.debug-enabled .textLayer .text-span {
    outline: 1px solid rgba(220, 38, 38, 0.28);
  }
  #pdf-root.debug-enabled .textLayer .text-span::after {
    content: attr(data-debug);
    position: absolute;
    top: -0.95rem;
    left: 0;
    color: #111827;
    background: rgba(255, 255, 255, 0.9);
    border: 1px solid rgba(17, 24, 39, 0.2);
    font-size: 9px;
    padding: 0 2px;
    border-radius: 2px;
    white-space: nowrap;
    pointer-events: none;
  }
  .text-span.link-highlighted {
    background: var(--link-bg, rgba(100,200,100,0.4));
    color: transparent;
  }
  .code-link-highlight {
    position: absolute;
    left: 0;
    right: 0;
    pointer-events: none;
    z-index: 1;
  }
  .link-dots {
    display: inline-flex;
    gap: 2px;
    margin-left: 4px;
    vertical-align: middle;
    flex-shrink: 0;
  }
  .link-dot {
    display: inline-block;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex-shrink: 0;
  }
  .spline-overlay {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
    overflow: visible;
    z-index: 20;
  }
  .link-tooltip {
    display: none;
    position: absolute;
    z-index: 50;
    background: #1e293b;
    color: #f1f5f9;
    border-radius: 6px;
    padding: 7px 10px;
    font-size: 12px;
    line-height: 1.5;
    max-width: 280px;
    pointer-events: none;
    box-shadow: 0 2px 10px rgba(0,0,0,0.35);
  }
  .link-tooltip p {
    margin: 4px 0 0;
    opacity: 0.88;
  }
  .tt-filename { font-weight: 600; margin: 0 0 4px; color: #cbd5e1; }
  .tt-match { font-weight: 600; }
  .tt-yes { color: #4ade80; }
  .tt-no { color: #f87171; }
  .proposal-popup-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(15, 23, 42, 0.35);
    z-index: 80;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1rem;
  }
  .proposal-popup {
    width: min(920px, 96vw);
    max-height: 90vh;
    overflow: auto;
    border: 1px solid #cbd5e1;
    border-radius: 10px;
    background: #ffffff;
    padding: 0.8rem;
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
  }
  .proposal-popup-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .proposal-popup-head h3 {
    margin: 0;
    font-size: 15px;
    color: #0f172a;
  }
  .proposal-meta {
    margin: 0;
    color: #64748b;
    font-size: 12px;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  }
  .proposal-actions {
    display: flex;
    gap: 0.4rem;
    flex-wrap: wrap;
  }
  .proposal-custom {
    width: 100%;
    box-sizing: border-box;
    border: 1px solid #cbd5e1;
    border-radius: 8px;
    padding: 0.5rem;
    font-size: 12px;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  }
  .proposal-buttons {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
  }
  .proposal-apply-status {
    margin: 0;
    font-size: 12px;
    color: #1d4ed8;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  }
  .proposal-list {
    border: 1px solid #e2e8f0;
    border-radius: 8px;
    background: #f8fafc;
    max-height: 30vh;
    overflow: auto;
    padding: 0.4rem;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  .proposal-row {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0.5rem;
    align-items: start;
    border-bottom: 1px solid #e2e8f0;
    padding: 0.28rem 0.2rem;
  }
  .proposal-row:last-child {
    border-bottom: 0;
  }
  .proposal-title {
    margin: 0;
    color: #0f172a;
    font-size: 12px;
    font-weight: 600;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  }
  .proposal-summary {
    margin: 0.1rem 0 0;
    color: #475569;
    font-size: 12px;
  }
  .agentTaskLayer {
    position: absolute;
    top: 0; left: 0;
    width: 100%; height: 100%;
    pointer-events: none;
    z-index: 3;
  }
  .agent-task-pulse {
    position: absolute;
    background: rgba(251, 191, 36, 0.22);
    animation: agent-task-pulse 1.4s ease-in-out infinite;
    pointer-events: none;
  }
  @keyframes agent-task-pulse {
    0%, 100% { opacity: 0.25; }
    50% { opacity: 0.75; }
  }
  .agent-task-badge {
    position: absolute;
    width: 15px;
    height: 15px;
    border-radius: 50%;
    background: #6366f1;
    color: white;
    font-size: 9px;
    font-weight: 700;
    display: flex;
    align-items: center;
    justify-content: center;
    pointer-events: none;
    z-index: 5;
    transform: translate(-14px, 0);
  }
"#;
