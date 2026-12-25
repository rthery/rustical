// Page behaviour outside the Lit components: copy, device tabs, trash, undo and toasts.
"use strict";
(() => {
  const TOAST = "diarium-toast";
  const t = (en, fr) => (document.documentElement.lang.startsWith("fr") ? fr : en);

  function toast(text, undo) {
    const box = document.querySelector(".toasts");
    if (!box) return;
    const item = document.createElement("div");
    item.className = "toast";
    const label = document.createElement("span");
    label.className = "toast__text";
    label.textContent = text;
    item.append(label);
    if (undo) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "btn";
      button.textContent = t("Undo", "Annuler");
      button.addEventListener("click", async () => {
        const res = await send(undo, { method: "POST", redirect: "manual" });
        if (res) location.reload();
      });
      item.append(button);
    }
    const close = document.createElement("button");
    close.type = "button";
    close.className = "icon-btn toast__close";
    close.setAttribute("aria-label", t("Dismiss", "Fermer"));
    close.textContent = "×";
    item.append(close);
    box.append(item);
    setTimeout(() => item.remove(), 8000);
  }

  // Null after a failure, which is shown as a toast.
  async function send(url, init) {
    try {
      const res = await fetch(url, init);
      if (res.ok || res.type === "opaqueredirect") return res;
      toast(t("That didn't work. Reload the page and try again.", "Cela n'a pas fonctionné. Rechargez la page et réessayez."));
    } catch {
      toast(t("Diarium can't be reached. Check the network and try again.", "Diarium est injoignable. Vérifiez le réseau et réessayez."));
    }
    return null;
  }

  function later(text, undo) {
    sessionStorage.setItem(TOAST, JSON.stringify({ text, undo }));
  }

  async function remove(href, permanent) {
    return send(href, { method: "DELETE", headers: { "X-No-Trashbin": permanent ? "1" : "0" } });
  }

  document.addEventListener("click", async (event) => {
    const button = event.target.closest("button");
    if (!button) return;
    const { tab, trash, destroy } = button.dataset;
    if (tab) {
      for (const b of document.querySelectorAll("[data-tab]")) b.setAttribute("aria-pressed", String(b === button));
      for (const p of document.querySelectorAll("[data-panel]")) p.hidden = p.dataset.panel !== tab;
    } else if (button.hasAttribute("data-copy")) {
      const label = button.querySelector("span") || button;
      await navigator.clipboard.writeText(button.parentElement.querySelector("code").textContent);
      label.textContent = t("Copied", "Copié");
    } else if (trash) {
      if (!(await remove(trash, false))) return;
      later(`${button.dataset.name} ${t("moved to trash", "mis à la corbeille")}`, button.dataset.restore);
      if (button.dataset.then) location.assign(button.dataset.then);
      else location.reload();
    } else if (destroy) {
      button.disabled = true;
      if (!(await remove(destroy, true))) {
        button.disabled = false;
        return;
      }
      later(`${button.dataset.name} ${t("deleted", "supprimé")}`);
      location.reload();
    }
  });

  document.addEventListener("submit", (event) => {
    const form = event.target;
    if (form.dataset.toast) later(form.dataset.toast);
    // A download leaves the page as it is: reload to list the new token.
    if (form.hasAttribute("data-reload")) setTimeout(() => location.reload(), 2000);
  });

  const stored = sessionStorage.getItem(TOAST);
  if (stored) {
    sessionStorage.removeItem(TOAST);
    const { text, undo } = JSON.parse(stored);
    toast(text, undo);
  }
})();
