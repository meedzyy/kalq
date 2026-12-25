// Dashboard view: responsive grid of saved charts with standalone HTML & bundle export.

import { hideTimeline, polishOption } from "./chart-fix.js";
import { stripCardTitles } from "./dash-tiles.js";
import { warningBox } from "./ui.js";
import { attachChartData } from "./chartdata.js";
import { ensureGl, glLoaded, needsGl } from "./gl.js";
import { apiDownload, apiFetch, isDarkTheme, toast } from "./api.js";
import { downloadBundle } from "./bundle-flow.js";

export class DashboardView {
  constructor(mountEl, { onEditChart, onDeleteChart, onEmptyAction }) {
    this.mount = mountEl;
    this.onEditChart = onEditChart;
    this.onDeleteChart = onDeleteChart;
    this.onEmptyAction = onEmptyAction;
    this.instances = [];
    this.animTimers = [];
    this.loaded = [];

    window.addEventListener("resize", () => this.resize());
    document.addEventListener("click", () => this._closeMenus());
  }

  disposeAll() {
    for (const id of this.animTimers) clearInterval(id);
    this.animTimers = [];
    for (const c of this.instances) c.dispose();
    this.instances = [];
  }

  _closeMenus() {
    this.mount.querySelectorAll(".dash-menu").forEach((m) => {
      m.hidden = true;
      m.parentElement.classList.remove("open");
      m.parentElement.querySelector("[aria-haspopup]")?.setAttribute("aria-expanded", "false");
    });
  }

  _menu(item, displayTitle) {
    const wrap = document.createElement("div");
    wrap.className = "dash-card-actions";
    const trigger = document.createElement("button");
    trigger.type = "button";
    trigger.className = "btn btn-ghost btn-sm";
    trigger.textContent = "\u22ef";
    trigger.setAttribute("aria-label", `Actions for ${displayTitle}`);
    trigger.setAttribute("aria-haspopup", "menu");
    trigger.setAttribute("aria-expanded", "false");
    const menu = document.createElement("div");
    menu.className = "dash-menu";
    menu.setAttribute("role", "menu");
    menu.hidden = true;
    const mk = (label, cls, fn) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = `dropdown-item ${cls}`;
      b.setAttribute("role", "menuitem");
      b.textContent = label;
      b.addEventListener("click", (ev) => {
        ev.stopPropagation();
        this._closeMenus();
        fn();
      });
      return b;
    };
    const label = document.createElement("div");
    label.className = "dropdown-label";
    label.textContent = item.name;
    menu.append(
      label,
      mk("Edit chart", "", () => this.onEditChart && this.onEditChart(item.name)),
      mk("Delete chart", "danger", () => this.onDeleteChart && this.onDeleteChart(item.name))
    );
    trigger.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const open = menu.hidden;
      this._closeMenus();
      menu.hidden = !open;
      wrap.classList.toggle("open", open);
      trigger.setAttribute("aria-expanded", open ? "true" : "false");
    });
    menu.addEventListener("click", (ev) => ev.stopPropagation());
    wrap.append(trigger, menu);
    return wrap;
  }

  async refresh() {
    this.disposeAll();
    this.mount.innerHTML = "";
    this.loaded = [];

    let list;
    try {
      list = await apiFetch("/api/charts");
    } catch (err) {
      toast(err.message, "error");
      return;
    }

    const sub = document.getElementById("dash-subtitle");
    if (sub) sub.textContent = list.length === 1 ? "1 saved chart" : `${list.length} saved charts`;

    if (!list.length) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.innerHTML = `<h3>No saved charts yet</h3><p>Build a chart in the chart builder and save it to see it here.</p>`;
      const go = document.createElement("button");
      go.type = "button";
      go.className = "btn btn-primary";
      go.textContent = "Open chart builder";
      go.addEventListener("click", () => this.onEmptyAction && this.onEmptyAction());
      empty.appendChild(go);
      this.mount.appendChild(empty);
      return;
    }

    // Skeleton cards first so the layout does not jump while charts render.
    const cards = list.map((item) => {
      const card = document.createElement("section");
      card.className = "dash-card";
      card.dataset.chart = item.name;
      const head = document.createElement("div");
      head.className = "dash-card-header";
      const heading = document.createElement("div");
      heading.className = "dash-card-heading";
      const title = document.createElement("span");
      title.className = "dash-card-title";
      title.textContent = item.name;
      heading.appendChild(title);
      const canvas = document.createElement("div");
      canvas.className = "dash-chart skeleton";
      head.append(heading);
      const dataHost = document.createElement("div");
      card.append(head, canvas, dataHost);
      this.mount.appendChild(card);
      return { item, card, head, heading, title, canvas, dataHost };
    });

    for (const c of cards) {
      try {
        const data = await apiFetch(`/api/charts/${encodeURIComponent(c.item.name)}?theme=${isDarkTheme() ? "dark" : "light"}`);
        const display = (data.spec && data.spec.title) || c.item.name;
        c.title.textContent = display;
        c.title.title = display;
        const subEl = document.createElement("span");
        subEl.className = "dash-card-sub";
        subEl.textContent = [data.mark, data.rows !== undefined ? `${data.rows.toLocaleString()} rows` : null]
          .filter(Boolean)
          .join(" \u00b7 ");
        c.heading.appendChild(subEl);
        c.head.appendChild(this._menu(c.item, display));
        const warn = warningBox(data.warnings);
        if (warn) c.head.after(warn);
        c.canvas.classList.remove("skeleton");
        c.card.dataset.mark = data.mark || "";
        c.canvas.setAttribute("role", "img");
        c.canvas.setAttribute("aria-label", display);
        this.loaded.push({ canvas: c.canvas, option: data.option });
        const subtitle = this._mountOne(c.card, c.canvas, c.dataHost, data.option);
        if (subtitle) {
          const desc = document.createElement("span");
          desc.className = "dash-card-desc";
          desc.textContent = subtitle;
          desc.title = subtitle;
          c.heading.appendChild(desc);
        }
        attachChartData(c.dataHost, c.canvas, data.option, `${display} data`);
      } catch (err) {
        c.canvas.classList.remove("skeleton");
        c.head.appendChild(this._menu(c.item, c.item.name));
        c.canvas.textContent = `Error: ${err.message}`;
      }
    }
  }

  _mountOne(card, canvas, dataHost, option) {
    if (!window.echarts) return "";
    if (needsGl(option) && !glLoaded()) {
      // 3D / globe cards wait for echarts-gl, which is only fetched when a chart needs it
      ensureGl().then(() => canvas.isConnected && this._mountOne(card, canvas, dataHost, option)).catch(() => {});
      return stripCardTitles(option).subtitle;
    }
    const inst = window.echarts.init(canvas, isDarkTheme() ? "dark" : null, { renderer: "canvas" });
    const { option: stripped, subtitle } = stripCardTitles(option);
    const tl = option?.baseOption?.timeline;
    const frames = Array.isArray(tl?.data) ? tl.data : [];
    const hasTimeline = frames.length > 0;
    const opt = polishOption(hasTimeline ? hideTimeline(stripped) : stripped, { card: true });
    opt.backgroundColor = "transparent";
    if (opt.baseOption) opt.baseOption.backgroundColor = "transparent";
    inst.setOption(opt, true);
    canvas._kalqOption = option; // raw option for exports (they keep the chart title)
    this.instances.push(inst);

    if (hasTimeline) {
      this._mountPlaybackBar(card, dataHost, inst, frames, tl);
    }
    return subtitle;
  }

  _mountPlaybackBar(card, beforeEl, inst, frames, tl) {
    const bar = document.createElement("div");
    bar.className = "dtile-anim";
    bar.setAttribute("role", "group");
    bar.setAttribute("aria-label", "Animation playback");

    const prevBtn = document.createElement("button");
    prevBtn.type = "button";
    prevBtn.className = "btn btn-ghost btn-sm dtile-anim-prev";
    prevBtn.setAttribute("aria-label", "Previous frame");
    prevBtn.textContent = "Prev";

    const playBtn = document.createElement("button");
    playBtn.type = "button";
    playBtn.className = "btn btn-secondary btn-sm dtile-anim-play";
    playBtn.textContent = "Pause";

    const nextBtn = document.createElement("button");
    nextBtn.type = "button";
    nextBtn.className = "btn btn-ghost btn-sm dtile-anim-next";
    nextBtn.setAttribute("aria-label", "Next frame");
    nextBtn.textContent = "Next";

    const scrub = document.createElement("input");
    scrub.type = "range";
    scrub.className = "dtile-anim-scrub";
    scrub.min = "0";
    scrub.max = String(Math.max(0, frames.length - 1));
    scrub.step = "1";
    scrub.value = "0";
    scrub.setAttribute("aria-label", "Animation frame");

    const label = document.createElement("span");
    label.className = "dtile-anim-label";
    label.setAttribute("aria-live", "polite");

    const sync = (idx) => {
      scrub.value = String(idx);
      const txt = String(frames[idx] ?? "");
      scrub.setAttribute("aria-valuetext", txt);
      label.textContent = txt;
    };
    const go = (i) => {
      const n = frames.length;
      if (!n) return;
      const idx = ((i % n) + n) % n;
      inst.dispatchAction({ type: "timelineChange", currentIndex: idx });
      sync(idx);
    };

    let timer = null;
    let playing = false;
    const interval = Math.max(300, Number(tl?.playInterval) || 1200);
    const setPlaying = (next) => {
      playing = next;
      playBtn.textContent = playing ? "Pause" : "Play";
      playBtn.setAttribute("aria-label", playing ? "Pause animation" : "Play animation");
      playBtn.setAttribute("aria-pressed", String(playing));
      if (timer) {
        clearInterval(timer);
        this.animTimers = this.animTimers.filter((t) => t !== timer);
        timer = null;
      }
      if (playing && frames.length > 1) {
        timer = setInterval(() => go(Number(scrub.value) + 1), interval);
        this.animTimers.push(timer);
      }
    };

    prevBtn.addEventListener("click", () => go(Number(scrub.value) - 1));
    nextBtn.addEventListener("click", () => go(Number(scrub.value) + 1));
    playBtn.addEventListener("click", () => setPlaying(!playing));
    scrub.addEventListener("input", () => go(Number(scrub.value)));

    bar.append(prevBtn, playBtn, nextBtn, scrub, label);
    card.insertBefore(bar, beforeEl);
    sync(0);
    const reduced = typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
    setPlaying(!reduced && tl?.autoPlay !== false);
  }

  rerenderTheme() {
    // chart text colours come from the spec's theme, so re-fetch for the new theme
    this.refresh();
  }

  resize() {
    for (const c of this.instances) c.resize();
  }

  async exportHtml() {
    try {
      await apiDownload("/api/dashboard/html", { method: "GET" }, "dashboard.html");
      toast("Downloaded standalone dashboard.html", "success");
    } catch (err) {
      toast(err.message, "error");
    }
  }

  async exportBundle() {
    try {
      const out = await downloadBundle({
        download: (path, options) => apiDownload(path, options, "kalq-bundle.zip"),
        confirm: (message) => window.confirm(message),
      });
      if (out === "declined") {
        toast("Bundle not written: some tables read files outside the project", "error");
      } else {
        const copied = out === "copied" ? " (outside files copied into data/)" : "";
        toast(`Downloaded reproducible bundle (.zip)${copied}`, "success");
      }
    } catch (err) {
      toast(err.message, "error");
    }
  }
}
