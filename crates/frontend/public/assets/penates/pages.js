// What the calendar and the contacts pages share: swapping parts, sending changes, dialogs
// (Lific PEN-DOC-27).
"use strict";
window.diariumPages = (HOME, { keep, ready, submit }) => {
  const $ = (s, from = document) => from.querySelector(s);
  const $$ = (s, from = document) => [...from.querySelectorAll(s)];
  const t = (en, fr) => (document.documentElement.lang.startsWith("fr") ? fr : en);
  const phone = () => matchMedia("(max-width: 767.98px)").matches;

  /* The server */

  const OFFLINE = () => t("No connection. Check the Wi-Fi or the VPN, then try again.", "Pas de connexion. Vérifie le Wi-Fi ou le VPN, puis réessaie.");

  // What was answered, or `error` in words.
  async function send(path, body, type) {
    let res;
    try {
      res = await fetch(`${HOME}/${path}`, { method: "POST", redirect: "manual", headers: { "Content-Type": type }, body });
    } catch {
      return { error: OFFLINE(), lost: true };
    }
    if (res.type === "opaqueredirect") return { error: t("You are signed out. Reload the page.", "Tu es déconnecté. Recharge la page.") };
    const answer = await res.json().catch(() => ({}));
    if (res.ok) return answer;
    return { changed: answer.changed, unsure: answer.unsure, error: answer.error || t("That didn't work. Try again.", "Ça n'a pas marché. Réessaie.") };
  }

  const post = (path, body) => send(path, JSON.stringify(body), "application/json");

  // One of these pages, or null when the browser must open it itself.
  async function load(url) {
    const res = await fetch(url);
    const isOurs = !res.redirected && (res.headers.get("Content-Type") || "").startsWith("text/html");
    const page = isOurs && new DOMParser().parseFromString(await res.text(), "text/html");
    return page && $("#cal", page) ? page : null;
  }

  let turn = 0;
  // `push`: true for a new step back, "replace" for the same one, false when there is one.
  async function go(url, push = true) {
    const mine = ++turn;
    $("#cal")?.setAttribute("aria-busy", "true");
    let page;
    try {
      page = await load(url);
    } catch {
      $("#cal")?.removeAttribute("aria-busy");
      toast(OFFLINE());
      return false;
    }
    if (mine !== turn) return false;
    if (!page) {
      location.assign(url);
      return false;
    }
    const kept = keep?.();
    for (const d of $$("dialog[open]")) d.close();
    $("#main").replaceChildren(...$("#main", page).childNodes);
    const side = $("#sidebar");
    const at = side.scrollTop;
    side.replaceChildren(...$("#sidebar", page).childNodes);
    side.scrollTop = at;
    document.title = page.title;
    if (push === "replace") history.replaceState(null, "", url);
    else if (push) {
      history.pushState(null, "", url);
      if (side.matches(":popover-open")) side.hidePopover();
    }
    kit.loaded = Date.now();
    ready(kept);
    return true;
  }
  const refresh = () => go(location.href, false);

  function toast(text, undo) {
    const item = document.createElement("div");
    item.className = "toast";
    const label = document.createElement("span");
    label.className = "toast__text";
    label.textContent = text;
    item.append(label);
    const button = (name, content, act) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = name;
      b.textContent = content;
      b.addEventListener("click", () => {
        item.remove();
        act?.();
      });
      item.append(b);
      return b;
    };
    if (undo) {
      button("btn", t("Undo", "Annuler"), async () => {
        const { error } = await post("undo", { undo });
        await refresh();
        toast(error || t("Undone", "Annulé"));
      });
    }
    button("icon-btn", "×").setAttribute("aria-label", t("Dismiss", "Fermer"));
    $(".toasts").replaceChildren(item);
    setTimeout(() => item.remove(), 8000);
  }

  /* Dialogs */

  function open(dialog, near) {
    dialog.style.left = dialog.style.top = "";
    if (!dialog.open) dialog.showModal();
    if (!near || phone() || !dialog.classList.contains("float")) return;
    const { offsetWidth: w, offsetHeight: h } = dialog;
    let x = near.right + 8;
    if (x + w > innerWidth - 12) x = near.left - w - 8;
    if (x < 12) x = Math.max(12, Math.min(innerWidth - w - 12, near.left + near.width / 2 - w / 2));
    dialog.style.left = `${x}px`;
    dialog.style.top = `${Math.max(12, Math.min(innerHeight - h - 12, near.top))}px`;
  }

  function fail(box, text) {
    const line = $("[data-error]", box);
    line.hidden = !text;
    if (text) $("span", line).textContent = text;
  }

  // A mail that may have left is sent again only by a button that says so.
  function offerAgain(form, on) {
    const again = $("[data-anyway]", form);
    if (!again) return;
    again.hidden = !on;
    $("[data-first]", form).hidden = on;
    // Not on this button: a second Enter must not send.
    if (on) $("[data-close]", form).focus();
  }

  // Sends the form of a dialog, which stays open and says why when it is refused.
  function ask(dialog, near, send) {
    const form = $("form", dialog);
    fail(form, "");
    offerAgain(form, false);
    form.onsubmit = async (e) => {
      e.preventDefault();
      if (form.ariaBusy) return;
      form.ariaBusy = "true";
      const answer = await send(form);
      form.ariaBusy = null;
      if (answer.unsure) offerAgain(form, true);
      if (answer.error) return fail(form, answer.error);
      dialog.close();
    };
    open(dialog, near);
  }

  document.addEventListener("submit", (e) => {
    const form = e.target;
    if (form.id === "form") {
      e.preventDefault();
      submit(form);
    } else if (form.getAttribute("action")?.startsWith(HOME)) {
      e.preventDefault();
      go(`${form.getAttribute("action")}?${new URLSearchParams(new FormData(form))}`);
    }
  });

  document.addEventListener("keydown", (e) => {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.target.matches("input:not([type=checkbox]), select, textarea") || $("#form")) return;
    if ($(".popover:popover-open")) return;
    const dialog = $("dialog[open]");
    if (e.key === "/" && !dialog) {
      e.preventDefault();
      return $$("form.search input").find((i) => i.offsetWidth)?.focus();
    }
    const act = /^[a-z]$/i.test(e.key) && $(`[data-key~="${e.key.toLowerCase()}"]`, dialog || document);
    if (!act) return;
    e.preventDefault();
    act.click();
  });

  addEventListener("popstate", () => go(location.href, false));

  // A link of these pages, clicked without asking for another tab.
  const isOurs = (e, a) => !(e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || a.origin !== location.origin || !a.pathname.startsWith(HOME) || a.hasAttribute("download"));

  const kit = { $, $$, t, phone, OFFLINE, send, post, load, go, refresh, toast, open, fail, ask, isOurs, loaded: Date.now() };
  return kit;
};
