// The contacts pages: search, choice, forms and groups (Lific PEN-DOC-27).
"use strict";
(() => {
  const HOME = "/frontend/contacts";
  const LIST = "diarium-contacts-list";
  const PHOTO_SIDE = 512;
  const kit = window.diariumPages(HOME, { ready: () => ready(), submit: (form) => save(form) });
  const { $, $$, t, phone, post, load, go, refresh, toast, open, fail, ask } = kit;
  const of = (el) => JSON.parse(el.closest("[data-ref]").dataset.ref);
  const same = (a, b) => a.c === b.c && a.o === b.o;
  const url = (page, { c, o }) => `${HOME}/${page}?${new URLSearchParams({ c, o })}`;
  const isOn = (el) => el.getAttribute("aria-pressed") === "true";
  const press = (el, on) => el.setAttribute("aria-pressed", String(on));

  async function finish(answer, text, to) {
    if (answer.error) return toast(answer.error);
    if (to) await go(to);
    else await refresh();
    toast(text, answer.undo);
  }

  /* The people chosen, by their checkbox */

  const chosen = () => {
    const seen = new Map();
    for (const box of $$("[data-pick]:checked")) {
      const row = box.closest("[data-ref]");
      seen.set(row.dataset.ref, row);
    }
    return [...seen.values()];
  };

  function select() {
    const rows = chosen();
    const bar = $("#selection");
    bar.hidden = !rows.length;
    for (const row of $$(".prow")) row.classList.toggle("is-on", $("[data-pick]", row).checked);
    if (!rows.length) return;
    const count = $("[data-selected]", bar);
    count.textContent = `${rows.length} ${count.dataset.selected}`;
    const mails = rows.map((r) => r.dataset.mail).filter(Boolean);
    const write = $("[data-write]", bar);
    write.hidden = !mails.length;
    write.href = `mailto:${mails.map(encodeURIComponent).join(",")}`;
    $("[data-act=merge-two]", bar).hidden = rows.length !== 2;
  }

  const clear = () => {
    for (const box of $$("[data-pick]:checked")) box.checked = false;
    select();
  };

  // The contacts a button is about: those chosen, or the one of the page.
  const targets = () => {
    const rows = chosen();
    return rows.length ? rows : $$(".scroll[data-ref]");
  };

  /* Groups */

  function askName(old, send) {
    const dialog = $("#name");
    for (const el of $$("[data-new]", dialog)) el.hidden = !!old;
    for (const el of $$("[data-rename]", dialog)) el.hidden = !old;
    const input = $("[name=name]", dialog);
    input.value = old || "";
    ask(dialog, null, () => send(input.value.trim()));
  }

  // Asks for people, and gives them to `send`.
  async function askPeople({ title, one, hide, act, send }) {
    let page;
    try {
      page = await load(`${HOME}/pick${one ? "?one=1" : ""}`);
    } catch {
      return toast(kit.OFFLINE());
    }
    const list = page && $(".cal .pick", page);
    if (!list) return location.reload();
    for (const row of $$(".check-row", list)) if (hide(row)) row.remove();
    const dialog = $("#people");
    const button = $("[type=submit]", dialog);
    $("#people-title").textContent = title;
    $("[data-narrow]", dialog).value = "";
    $("[data-list]", dialog).replaceChildren(...list.childNodes);
    const picked = () => $$("[name=who]:checked", dialog).map((i) => JSON.parse(i.value));
    const count = () => {
      const n = picked().length;
      button.disabled = !n;
      button.textContent = one || !n ? act : `${act} (${n})`;
    };
    $("[data-list]", dialog).onchange = count;
    count();
    ask(dialog, null, () => send(picked()));
  }

  const inGroup = (group) => (row) => JSON.parse(row.dataset.g).includes(group);
  // An id from the server: an address never says the name of a group.
  const groupUrl = ({ group }) => `${HOME}?g=${group}`;

  function addPeople(group) {
    askPeople({
      title: `${t("Add to", "Ajouter à")} ${group}`,
      hide: inGroup(group),
      act: t("Add", "Ajouter"),
      send: async (contacts) => {
        const answer = await post("group", { contacts, group, on: true });
        if (!answer.error) setTimeout(() => finish(answer, `${contacts.length} ${t("added to", "dans")} ${group}`, groupUrl(answer)));
        return answer;
      },
    });
  }

  // A checkbox for each group, on when all of `rows` are in it.
  function askGroups(rows) {
    const dialog = $("#groups");
    const contacts = rows.map(of);
    const groups = rows.map((r) => JSON.parse(r.dataset.g));
    const boxes = $$("[type=checkbox]", dialog);
    for (const box of boxes) {
      const n = groups.filter((g) => g.includes(box.value)).length;
      box.checked = n === rows.length;
      box.indeterminate = n > 0 && n < rows.length;
      box.dataset.was = box.indeterminate ? "" : box.checked;
    }
    ask(dialog, null, async () => {
      let last = {};
      let n = 0;
      for (const box of boxes) {
        if (box.indeterminate || String(box.checked) === box.dataset.was) continue;
        last = await post("group", { contacts, group: box.value, on: box.checked });
        if (last.error) return last;
        // Sent already, if the next one is refused.
        box.dataset.was = box.checked;
        n++;
      }
      if (n) setTimeout(() => finish({ undo: n === 1 ? last.undo : undefined }, t("Groups changed", "Groupes modifiés")));
      return {};
    });
  }

  /* The form */

  let photo;

  // Read before a line is added or removed, and compared when saved.
  const linesOf = (form, name) =>
    [...$(`[data-lines=${name}]`, form).children].map((line) => {
      const kind = $("[data-kind]", line);
      const item = line.dataset.at ? { at: +line.dataset.at } : {};
      if (kind.value) item.kind = kind.value;
      if (name !== "addresses") return { ...item, value: $("[data-value]", line).value.trim() };
      return { ...item, value: Object.fromEntries($$("[data-part]", line).map((i) => [i.dataset.part, i.value.trim()])) };
    });
  const isEmpty = ({ value }) => (typeof value === "string" ? !value : Object.values(value).every((v) => !v));
  const LINES = ["emails", "phones", "addresses"];
  const birthdayOf = (f) => [f["bd-day"].value.trim(), f["bd-month"].value, f["bd-year"].value.trim()];
  const chips = (form) => $$("[data-group]", form).filter(isOn).map((c) => c.dataset.group);

  function read(form) {
    const f = form.elements;
    const now = { birthday: birthdayOf(f), groups: chips(form), book: f.book.value };
    for (const n of ["first", "last", "shown", "org", "job", "note"]) if (!f[n].disabled) now[n] = f[n].value;
    for (const n of LINES) now[n] = linesOf(form, n);
    return now;
  }

  async function save(form) {
    if (form.ariaBusy) return;
    const again = $("[data-again]", form);
    const refuse = ({ error, changed }) => {
      fail(form, error);
      again.hidden = !changed;
      again.href = location.href;
      form.scrollTop = 0;
    };
    refuse({});
    const now = read(form);
    const old = form.dataset.contact && JSON.parse(form.dataset.contact);
    const body = old ? { contact: old, tag: form.dataset.tag } : { book: now.book };
    // Only what changed is sent, so that the rest is left alone. A line that was there is sent
    // even when it looks empty: it can hold what the form doesn't show.
    for (const [n, value] of Object.entries(now)) if (JSON.stringify(value) !== JSON.stringify(form.was[n])) body[n] = value;
    for (const n of LINES) if (body[n]) body[n] = body[n].filter((l) => l.at !== undefined || !isEmpty(l));
    if (!old) for (const n of ["first", "emails", "phones", "groups"]) body[n] ??= LINES.includes(n) ? now[n].filter((l) => !isEmpty(l)) : now[n];
    if (!old) body.last ??= now.last;
    if (body.birthday) {
      const [day, month, year] = body.birthday.map((v) => (v ? Number(v) : null));
      if ([day, month, year].some(Number.isNaN) || (!day !== !month) || (year && !day)) return refuse({ error: t("Check the birthday: it needs a day and a month.", "Vérifie l'anniversaire : il faut un jour et un mois.") });
      body.birthday = day ? { day, month, year } : null;
    }
    if (photo !== undefined) body.photo = photo;
    form.ariaBusy = "true";
    const answer = await post("save", body);
    form.ariaBusy = null;
    if (answer.error) return refuse(answer);
    await finish(answer, old ? t("Saved", "Enregistré") : t("Contact created", "Contact créé"), url("contact", answer.contact));
  }

  // Made small here: what is sent has no place or date of the camera in it.
  async function setPhoto(form, file) {
    const canvas = $("canvas", form);
    try {
      const image = await createImageBitmap(file);
      const scale = Math.min(1, PHOTO_SIDE / Math.max(image.width, image.height));
      canvas.width = Math.max(1, Math.round(image.width * scale));
      canvas.height = Math.max(1, Math.round(image.height * scale));
      const to = canvas.getContext("2d");
      to.fillStyle = "#fff";
      to.fillRect(0, 0, canvas.width, canvas.height);
      to.drawImage(image, 0, 0, canvas.width, canvas.height);
      image.close();
    } catch {
      return toast(t("This photo can't be used. Choose a JPEG or PNG picture.", "Cette photo ne convient pas. Choisis une image JPEG ou PNG."));
    }
    photo = canvas.toDataURL("image/jpeg", 0.85).split(",")[1];
    showPhoto(form, true);
  }

  function showPhoto(form, on) {
    $("canvas", form).hidden = !on;
    $(".epic__p > .avatar--xl", form).hidden = on;
    $("[data-act=no-photo]", form).hidden = !on;
  }

  /* Merge and import */

  const pairOf = (article, second_name) => ({ ...JSON.parse(article.dataset.pair), second_name });

  async function merge(pairs) {
    const answer = await post("merge", { pairs });
    if (!answer.error) {
      const text = pairs.length > 1 ? `${pairs.length} ${t("pairs merged", "paires fusionnées")}` : t("Merged into one contact", "Fusionnés en un contact");
      setTimeout(() => finish(answer, text, new URLSearchParams(location.search).has("c2") ? url("contact", answer.contact) : undefined));
    }
    return answer;
  }

  async function importFile(dialog, file) {
    const limit = +dialog.dataset.limit;
    if (!file || dialog.ariaBusy) return;
    if (file.size > limit * 1e6) return fail(dialog, `${t("This file is larger than", "Ce fichier dépasse")} ${limit} ${t("MB. Cut it in two.", "Mo. Coupe-le en deux.")}`);
    fail(dialog, "");
    dialog.ariaBusy = "true";
    const book = $("[name=book]", dialog).value;
    const answer = await kit.send(`import?${new URLSearchParams({ b: book })}`, await file.text(), "text/vcard");
    dialog.ariaBusy = null;
    if (answer.error) return fail(dialog, answer.error);
    dialog.close();
    const parts = [`${answer.added} ${t("imported", "importés")}`];
    if (answer.known) parts.push(`${answer.known} ${t("there already", "déjà là")}`);
    if (answer.unreadable) parts.push(`${answer.unreadable} ${t("unreadable", "illisibles")}`);
    finish(answer, parts.join(", "), HOME);
  }

  /* Clicks, keys and fields */

  const actions = {
    clear,
    print: () => print(),
    copy: async (b) => {
      const done = await navigator.clipboard?.writeText(b.dataset.value).then(() => true, () => false);
      toast(done ? t("Copied", "Copié") : t("Couldn't copy.", "Copie impossible."));
    },
    star: async (b) => {
      const contact = of(b);
      const on = !isOn(b);
      const { error } = await post("star", { contact, on });
      if (error) return toast(error);
      await refresh();
      $$("[data-ref]").find((r) => r.offsetWidth && same(of(r), contact))?.querySelector(".star")?.focus();
    },
    delete: async () => {
      const rows = targets();
      const [first] = rows;
      const text = rows.length > 1 ? `${rows.length} ${t("contacts are in the trash", "contacts sont dans la corbeille")}` : `${first.dataset.name || $(".prow__b", first).textContent} ${t("is in the trash", "est dans la corbeille")}`;
      const answer = await post("delete", { contacts: rows.map(of) });
      finish(answer, text, $(".scroll[data-ref]") ? sessionStorage.getItem(LIST) || HOME : undefined);
    },
    groups: () => askGroups(targets()),
    "group-them": () => {
      const contacts = targets().map(of);
      $("#groups").close();
      askName("", async (group) => {
        const answer = await post("group", { contacts, group, on: true });
        if (!answer.error) setTimeout(() => finish(answer, `${t("Group created:", "Groupe créé :")} ${group}`));
        return answer;
      });
    },
    // A group lives in its people: it needs one to exist.
    "new-group": () =>
      askName("", async (group) => {
        setTimeout(() => addPeople(group));
        return {};
      }),
    "add-people": () => addPeople($("[data-group].plist").dataset.group),
    "rename-group": () => {
      const { group } = $("[data-group].plist").dataset;
      askName(group, async (name) => {
        const answer = await post("regroup", { group, name });
        if (!answer.error) setTimeout(() => finish(answer, t("Group renamed", "Groupe renommé"), groupUrl(answer)));
        return answer;
      });
    },
    "delete-group": async () => {
      const { group } = $("[data-group].plist").dataset;
      const answer = await post("regroup", { group });
      finish(answer, t(`Group ${group} deleted, its people are kept`, `Groupe ${group} supprimé, ses personnes sont gardées`), HOME);
    },
    "merge-two": () => {
      const [a, b] = chosen().map(of);
      go(`${HOME}/doubles?${new URLSearchParams({ ...a, c2: b.c, o2: b.o })}`);
    },
    "merge-with": () => {
      const me = of($(".scroll[data-ref]"));
      askPeople({
        title: t("Merge with", "Fusionner avec"),
        one: true,
        hide: (row) => same(JSON.parse($("input", row).value), me),
        act: t("Continue", "Continuer"),
        send: async ([other]) => {
          setTimeout(() => go(`${HOME}/doubles?${new URLSearchParams({ ...me, c2: other.c, o2: other.o })}`));
          return {};
        },
      });
    },
    merge: (b) => {
      const pair = b.closest("[data-pair]");
      ask($("dialog", pair), null, (form) => merge([pairOf(pair, form.elements.name.value === "two")]));
    },
    "merge-all": () => ask($("#merge-all"), null, () => merge($$("[data-pair]").slice(0, 50).map((p) => pairOf(p, false)))),
    apart: async (b) => {
      const { one, two } = JSON.parse(b.closest("[data-pair]").dataset.pair);
      const { error } = await post("apart", { one, two, apart: true });
      if (error) return toast(error);
      await refresh();
      toast(t("Kept apart", "Gardés séparés"));
    },
    restore: async (b) => {
      const { name } = b.closest("[data-ref]").dataset;
      finish(await post("restore", { contact: of(b) }), `${name} ${t("is back", "est de retour")}`);
    },
    import: () => {
      const dialog = $("#import");
      $("form", dialog).reset();
      fail(dialog, "");
      open(dialog);
    },
    "add-line": (b) => {
      const { line } = b.dataset;
      const box = $(`[data-lines=${line}]`);
      box.append($(`#line-${line}`).content.cloneNode(true));
      $("input, textarea", box.lastElementChild).focus();
    },
    "remove-line": (b) => b.closest("[data-lines] > *").remove(),
    chip: (b) => press(b, !isOn(b)),
    "new-chip": (b) =>
      askName("", async (group) => {
        const known = $$("[data-group]", b.form).find((c) => c.dataset.group === group);
        const chip = known || Object.assign(document.createElement("button"), { type: "button", className: "chip", textContent: group });
        Object.assign(chip.dataset, { act: "chip", group });
        press(chip, true);
        if (!known) b.before(chip);
        return {};
      }),
    "no-photo": (b) => {
      photo = null;
      showPhoto(b.form, false);
      const shown = $(".epic__p .avatar", b.form);
      if ($("img", shown)) shown.textContent = `${b.form.elements.first.value[0] || ""}${b.form.elements.last.value[0] || ""}`.toUpperCase();
      b.form.elements.photo.value = "";
    },
  };

  document.addEventListener("click", (e) => {
    const { target } = e;
    const button = target.closest("button");
    if (button) {
      if ("close" in button.dataset) return button.closest("dialog").close();
      if ("jump" in button.dataset) return document.getElementById(`l-${button.dataset.jump}`)?.scrollIntoView({ block: "start" });
      // A menu closes on its choice.
      button.closest(".popover")?.hidePopover();
      return actions[button.dataset.act]?.(button);
    }
    const a = target.closest("a");
    if (a) {
      if (!kit.isOurs(e, a) || a.pathname === `${HOME}/export`) return;
      e.preventDefault();
      return go("back" in a.dataset ? sessionStorage.getItem(LIST) || HOME : a.href);
    }
    if (target.closest("label, input, dialog")) return;
    const row = target.closest(".prow");
    if (!row) return;
    // Once some are chosen on a phone, a touch chooses more.
    if (phone() && chosen().length) return $("[data-pick]", row).click();
    if (!getSelection().toString()) go(url("contact", of(row)));
  });

  // A long touch chooses.
  let held;
  const letGo = () => clearTimeout(held);
  document.addEventListener("pointerdown", (e) => {
    const row = e.pointerType !== "mouse" && e.target.closest(".prow");
    if (!row || e.target.matches("input")) return;
    held = setTimeout(() => {
      $("[data-pick]", row).click();
      addEventListener("click", (c) => (c.preventDefault(), c.stopPropagation()), { capture: true, once: true });
    }, 500);
  });
  for (const type of ["pointerup", "pointercancel", "pointermove", "scroll"]) document.addEventListener(type, letGo, { capture: true, passive: true });
  document.addEventListener("contextmenu", (e) => {
    if (e.target.closest(".prow") && matchMedia("(pointer: coarse)").matches) e.preventDefault();
  });

  document.addEventListener("change", async ({ target }) => {
    if (target.matches("[data-pick]")) {
      // Favorites are shown twice.
      const { ref } = target.closest("[data-ref]").dataset;
      for (const row of $$(".prow")) if (row.dataset.ref === ref) $("[data-pick]", row).checked = target.checked;
      return select();
    }
    if (target.name === "file") return importFile(target.closest("dialog"), target.files[0]);
    if (target.name === "photo") return target.files[0] && setPhoto(target.form, target.files[0]);
    if (target.form?.hasAttribute("data-prefs")) {
      const f = target.form.elements;
      const { error } = await post("prefs", { by_last: f.by_last.value === "1", book: f.book?.value || "" });
      toast(error || t("Saved", "Enregistré"));
    }
  });

  let typed;
  document.addEventListener("input", ({ target }) => {
    if (target.matches("[data-narrow]")) {
      const words = target.value.toLowerCase().split(/\s+/);
      for (const row of $$(".check-row", target.closest("dialog"))) row.hidden = !words.every((w) => row.textContent.toLowerCase().includes(w));
    }
    if (!target.matches("[data-find]")) return;
    clearTimeout(typed);
    typed = setTimeout(async () => {
      const inPage = !!target.closest("#main");
      const searching = new URLSearchParams(location.search).has("q");
      const to = target.value.trim() ? `${HOME}?${new URLSearchParams({ q: target.value })}` : HOME;
      if (!(await go(to, searching ? "replace" : true))) return;
      const field = inPage ? $("#main [data-find]") : target;
      if (!field || !inPage) return;
      field.value = target.value;
      field.focus();
      field.setSelectionRange(field.value.length, field.value.length);
    }, 250);
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && e.target.matches("#form input:not([type=file])")) e.preventDefault();
    if (e.key === "Escape" && !$("dialog[open], .popover:popover-open") && chosen().length) clear();
  });

  for (const type of ["dragover", "drop"]) {
    document.addEventListener(type, (e) => {
      const box = e.target.closest?.("[data-drop]");
      if (!box) return;
      e.preventDefault();
      if (type === "drop") importFile(box.closest("dialog"), e.dataTransfer.files[0]);
    });
  }

  // Phones change the same contacts.
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && Date.now() - kit.loaded > 60000 && !chosen().length && !$("#form, dialog[open], .popover:popover-open")) refresh();
  });

  async function withThem(box) {
    const html = await fetch(box.dataset.with).then((r) => (r.ok && !r.redirected ? r.text() : null)).catch(() => null);
    if (html === null) box.firstElementChild.textContent = t("The calendar could not be read.", "L'agenda n'a pas pu être lu.");
    else box.replaceChildren(...new DOMParser().parseFromString(html, "text/html").body.childNodes);
    box.removeAttribute("aria-busy");
  }

  function ready() {
    select();
    photo = undefined;
    const form = $("#form");
    if (form) {
      form.was = read(form);
      if (!form.dataset.contact) form.elements.first.focus();
    }
    const box = $("[data-with]");
    if (box) withThem(box);
    if ($(".plist, .dup, .bdrow")) sessionStorage.setItem(LIST, location.pathname + location.search);
  }
  ready();
})();
