// The calendar pages: swaps their parts, opens cards and forms, moves events (Lific PEN-DOC-27).
"use strict";
(() => {
  const HOME = "/frontend/agenda";
  const HOUR = 56;
  const kit = window.diariumPages(HOME, { keep: () => $(".wk__scroll")?.scrollTop, ready: (scroll) => ready(scroll), submit: (form) => saveForm(form) });
  const { $, $$, t, phone, OFFLINE, post, load, go, refresh, toast, open, fail, ask } = kit;
  const pad = (n) => String(n).padStart(2, "0");
  const hm = (m) => `${pad(Math.floor(m / 60) % 24)}:${pad(m % 60)}`;
  const minutes = (text) => text.split(":").reduce((h, m) => h * 60 + +m, 0);
  const addDays = (day, n) => {
    const d = new Date(`${day}T12:00:00Z`);
    d.setUTCDate(d.getUTCDate() + n);
    return d.toISOString().slice(0, 10);
  };
  const daysTo = (a, b) => Math.round((Date.parse(b) - Date.parse(a)) / 864e5);
  const spoken = (day) =>
    new Intl.DateTimeFormat(document.documentElement.lang, { weekday: "short", day: "numeric", month: "short", timeZone: "UTC" }).format(new Date(day));
  const data = () => JSON.parse($("#cal")?.dataset.cal || "{}");
  const ref = ({ c, o, k }) => ({ c, o, k });

  async function openCard(url, near) {
    let page;
    try {
      page = await load(url);
    } catch {
      return toast(OFFLINE());
    }
    if (!page) return location.assign(url);
    const card = $(".card-ev", page);
    if (!card) return toast($(".state__text", page)?.textContent || "");
    const dialog = $("#card");
    dialog.replaceChildren(card);
    dialog.setAttribute("aria-label", card.getAttribute("aria-label"));
    open(dialog, near);
  }

  // Mails with one name for all its tries, so that it leaves only once.
  function mailer(path) {
    let send = crypto.randomUUID();
    let again = {};
    return async (body) => {
      const answer = await post(path, { ...body, ...again, send });
      if (answer.unsure) {
        send = crypto.randomUUID();
        if (path === "answer") again = { again: true };
      }
      if (answer.lost) answer.error = t("No answer came, so the mail may have left. Once you are back online, press Send again: it won't leave twice.", "Pas de réponse, le mail est peut-être parti. Une fois la connexion revenue, appuie encore sur Envoyer : il ne partira pas deux fois.");
      return answer;
    };
  }

  // Asks whether the guests are told, one mail after the other.
  function tell(list) {
    const [first, ...rest] = list;
    const dialog = $("#tell");
    if (!first || !dialog) return;
    $("[data-invite]", dialog).hidden = first.cancelled;
    $("[data-cancel]", dialog).hidden = !first.cancelled;
    $("[data-who]", dialog).textContent = first.guests.join(", ");
    const mail = mailer("tell");
    ask(dialog, null, async () => {
      const answer = await mail({ event: { c: first.c, o: first.o }, tag: first.tag, cancelled: first.cancelled, guests: first.guests });
      if (!answer.error) toast(t("Mail sent", "Mail envoyé"));
      return answer;
    });
    dialog.addEventListener("close", () => tell(rest), { once: true });
  }

  async function finish(answer, text, url) {
    if (url) await go(url);
    else await refresh();
    toast(text, answer.undo);
    tell(answer.tell || []);
  }

  // Sends a change of `event`, after asking for which dates it is.
  async function change(path, event, body, { text, url, near, locked, refuse = toast }) {
    const send = async (scope) => {
      const answer = await post(path, { event: ref(event), tag: event.tag, scope, ...body });
      if (answer.error) return answer;
      setTimeout(() => finish(answer, text, url));
      return answer;
    };
    if (!event.repeats) {
      const answer = await send("all");
      if (answer.error) refuse(answer.error, answer.changed);
      return;
    }
    const dialog = $("#scope");
    const deletes = path === "delete";
    for (const el of $$("[data-change]", dialog)) el.hidden = deletes;
    for (const el of $$("[data-delete]", dialog)) el.hidden = !deletes;
    for (const el of $$("[name=scope]", dialog)) {
      el.closest("label").hidden = locked && el.value !== "all";
      el.checked = el.value === (locked ? "all" : "one");
    }
    ask(dialog, near, (form) => send(form.elements.scope.value));
  }

  /* A new event, in short */

  const place = (el, from, to) => {
    el.className = el.className.replace(/\b[hmef]\d+\b/g, "");
    el.classList.add(`h${Math.floor(from / 60)}`, `m${from % 60}`, `e${Math.floor(to / 60)}`, `f${to % 60}`);
  };

  let draft;
  function draw(slot, from, to) {
    if (!draft) {
      draft = document.createElement("div");
      draft.className = "ev block is-new tnum";
    }
    place(draft, from, to);
    draft.textContent = `${hm(from)} ${t("to", "à")} ${hm(to)}`;
    slot.append(draft);
    return draft;
  }
  const undraw = () => draft?.remove();

  function quick({ day, from, to, whole, near }) {
    const dialog = $("#quick");
    if (!dialog) return;
    const form = $("form", dialog);
    const f = form.elements;
    form.reset();
    dialog.dataset.is = whole ? "whole" : "";
    $("[data-hours]", form).hidden = whole;
    $("[data-whole]", form).hidden = !whole;
    f.first.value = day;
    f.from.value = whole ? "09:00" : hm(from);
    f.to.value = whole ? "10:00" : hm(to);
    retile(f.cal);
    dialog.addEventListener("close", undraw, { once: true });
    ask(dialog, near, async () => {
      const times = timesOf(f.first.value, f.first.value, f.from.value, f.to.value, whole);
      const answer = await post("save", { cal: f.cal.value, title: f.title.value, place: f.place.value, times });
      if (!answer.error) setTimeout(() => finish(answer, t("Event saved", "Événement enregistré")));
      return answer;
    });
  }

  // An end before the start is on the next day.
  function timesOf(first, last, from, to, all_day) {
    if (all_day) return { all_day: true, first, last };
    const [a, z] = [minutes(from), minutes(to)];
    return { all_day: false, first, last: first === last && z < a ? addDays(last, 1) : last, from: a, to: z };
  }

  function newAt(slot, from, to) {
    const day = slot.dataset.day;
    if (phone()) return go(`${HOME}/new?d=${day}&a=${from}`);
    const end = Math.min(1439, to ?? from + +($("#quick")?.dataset.length || 60));
    quick({ day, from, to: end, near: draw(slot, from, end).getBoundingClientRect() });
  }

  function newDay(day, near) {
    if (phone()) return go(`${HOME}/new?d=${day}&all=${day}`);
    quick({ day, whole: true, near });
  }

  async function moreOptions() {
    const form = $("#quick form");
    const f = Object.fromEntries(["title", "place", "cal", "first", "from", "to"].map((n) => [n, form.elements[n].value]));
    const whole = $("#quick").dataset.is ? `&all=${f.first}` : "";
    if (!(await go(`${HOME}/new?d=${f.first}&a=${minutes(f.from)}&z=${minutes(f.to)}${whole}`))) return;
    for (const n of ["title", "place", "cal"]) $("#form").elements[n].value = f[n];
    retile($("#form").elements.cal);
  }

  /* The form */

  function retile(select) {
    const { icon, shade } = select.selectedOptions[0].dataset;
    const tile = select.closest(".fact, .frow").querySelector(".tile");
    tile.className = `tile m-${shade}`;
    const use = $("use", tile);
    use.setAttribute("href", use.getAttribute("href").replace(/#.*/, `#${icon}`));
  }

  function repeatParts(form) {
    const f = form.elements;
    const { value } = f.repeat;
    $("[data-custom]", form).hidden = value !== "custom";
    $("[data-ends]", form).hidden = ["none", "keep"].includes(value);
    $("[data-weekdays]", form).hidden = f.unit.value !== "week";
  }

  function repeatOf(form) {
    const f = form.elements;
    const { value } = f.repeat;
    if (value === "none") return null;
    const rule = { day: { every: "day" }, week: { every: "week" }, work: { every: "week", weekdays: [0, 1, 2, 3, 4] }, month: { every: "month" }, nth: { every: "month", same_weekday: true }, year: { every: "year" } }[value] || {
      every: f.unit.value,
      interval: +f.interval.value,
      weekdays: f.unit.value === "week" ? $$("[name=weekday]:checked", form).map((i) => +i.value) : [],
    };
    if (f.ends.value === "until" && f.until.value) rule.until = f.until.value;
    if (f.ends.value === "count") rule.count = +f.count.value;
    return rule;
  }

  function addReminder(form) {
    const template = $(form.elements.all_day.checked ? "#reminder-day" : "#reminder-time");
    $("[data-reminders]", form).append(template.content.cloneNode(true));
  }

  function addGuest(form) {
    const input = $("[data-guest]", form);
    const address = input.value.trim().toLowerCase();
    if (!address) return;
    if (!input.checkValidity()) return input.reportValidity();
    if (!$$("[data-address]", form).some((g) => g.dataset.address === address)) {
      const name = $$("#people option").find((o) => o.value.toLowerCase() === address)?.label || address;
      const row = $("#guest").content.cloneNode(true).firstElementChild;
      row.dataset.address = address;
      $(".avatar", row).textContent = name[0].toUpperCase();
      $(".ell", row).textContent = name;
      $(".ell", row).title = address;
      $("button", row).setAttribute("aria-label", `${t("Remove", "Retirer")} ${name}`);
      $(".guests", form).append(row);
      form.dataset.guests = "changed";
    }
    input.value = "";
    input.focus();
  }

  let asked;
  function suggest(input) {
    clearTimeout(asked);
    const text = input.value.trim();
    if ($$("#people option").some((o) => o.value === text)) return addGuest(input.form);
    if (text.length < 2) return;
    asked = setTimeout(async () => {
      const found = await fetch(`${HOME}/people?q=${encodeURIComponent(text)}`).then((r) => r.json()).catch(() => []);
      if (!Array.isArray(found)) return;
      $("#people")?.replaceChildren(...found.map(([name, address]) => Object.assign(document.createElement("option"), { value: address, label: name || address })));
    }, 250);
  }

  async function saveForm(form) {
    if (form.ariaBusy) return;
    const f = form.elements;
    const event = form.dataset.event && JSON.parse(form.dataset.event);
    const body = { cal: f.cal.value, times: timesOf(f.first.value, f.last.value, f.from.value, f.to.value, f.all_day.checked), free: f.free.value === "1" };
    for (const n of ["title", "place", "note"]) if (!f[n].disabled) body[n] = f[n].value;
    if (f.repeat.value !== "keep") body.repeat = repeatOf(form);
    body.reminders = $$("[data-reminder]", form).map((s) => +s.value);
    if (form.dataset.guests) body.guests = $$("[data-address]", form).map((g) => g.dataset.address);
    const url = form.dataset.back.replace(/d=[\d-]+/, `d=${f.first.value}`);
    const text = t("Event saved", "Événement enregistré");
    const refuse = (error, changed) => {
      fail(form, error);
      const again = $("[data-again]", form);
      again.hidden = !changed;
      again.href = location.href;
      form.scrollTop = 0;
    };
    refuse("");
    form.ariaBusy = "true";
    if (event) await change("save", event, body, { text, url, refuse });
    else {
      const answer = await post("save", body);
      if (answer.error) refuse(answer.error);
      else await finish(answer, text, url);
    }
    form.ariaBusy = null;
  }

  /* Moving and stretching with a mouse */

  let drag;
  let eatClick = false;
  const under = (e) => {
    const slot = document.elementsFromPoint(e.clientX, e.clientY).find((el) => el.dataset?.day);
    if (!slot) return null;
    const y = e.clientY - slot.getBoundingClientRect().top;
    return { slot, day: slot.dataset.day, hours: slot.hasAttribute("data-slot"), at: Math.max(0, Math.min(1425, Math.round((y / HOUR) * 4) * 15)) };
  };

  document.addEventListener("pointerdown", (e) => {
    if (e.button || e.pointerType !== "mouse" || phone() || $("dialog[open]")) return;
    const at = under(e);
    const el = e.target.closest(".ev[data-ev]");
    if (!at) return;
    drag = { x: e.clientX, y: e.clientY, at };
    if (!el) {
      if (!at.hours || e.target.closest(".ev")) drag = null;
      return;
    }
    const event = JSON.parse(el.dataset.ev);
    const { times } = event;
    // One that ends at midnight stays on its day.
    const end = times.to || (times.last > times.first ? 1440 : 0);
    const oneDay = !times.all_day && (times.last === times.first || (end === 1440 && daysTo(times.first, times.last) === 1));
    if (at.hours && !oneDay) drag = null;
    else Object.assign(drag, { el, event, times, end, oneDay, stretch: !!e.target.closest(".grab") });
  });

  document.addEventListener("pointermove", (e) => {
    if (!drag || (!drag.on && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 5)) return;
    drag.on = true;
    const to = under(e);
    if (!to) return;
    const { at, el, times, end } = drag;
    if (!el) {
      const from = Math.min(at.at, to.at);
      Object.assign(drag, { from, to: Math.max(at.at, to.at, from + 15) });
      draw(at.slot, drag.from, drag.to);
      return;
    }
    el.classList.add("is-ghost");
    if (at.hours) {
      const length = end - times.from;
      const start = drag.stretch ? times.from : Math.max(0, Math.min(1440 - length, Math.round((times.from + to.at - at.at) / 15) * 15));
      const stop = drag.stretch ? Math.max(times.from + 15, to.at) : start + length;
      const day = drag.stretch || !to.hours ? times.first : to.day;
      if (!drag.shadow) {
        drag.shadow = el.cloneNode(true);
        drag.shadow.classList.remove("is-ghost");
        drag.shadow.classList.add("is-moving");
      }
      place(drag.shadow, start, stop);
      const hours = $(".block__h", drag.shadow);
      hours.hidden = false;
      hours.textContent = `${hm(start)} ${t("to", "à")} ${hm(stop)}`;
      $(`[data-slot][data-day="${day}"]`).append(drag.shadow);
      drag.now = { ...times, first: day, last: stop === 1440 ? addDays(day, 1) : day, from: start, to: stop % 1440 };
    } else {
      for (const c of $$(".is-drop")) c.classList.remove("is-drop");
      if (to.hours) return;
      to.slot.classList.add("is-drop");
      const by = daysTo(at.day, to.day);
      drag.now = { ...times, first: addDays(times.first, by), last: addDays(times.last, by) };
    }
  });

  const drop = () => {
    for (const c of $$(".is-drop")) c.classList.remove("is-drop");
    drag?.el?.classList.remove("is-ghost");
    drag?.shadow?.remove();
    const was = drag;
    drag = null;
    return was;
  };

  document.addEventListener("pointerup", () => {
    const was = drop();
    if (!was?.on) return;
    eatClick = true;
    setTimeout(() => (eatClick = false));
    if (!was.el) return newAt(was.at.slot, was.from, was.to);
    const { now, times, event, el } = was;
    if (!now || JSON.stringify(now) === JSON.stringify(times)) return;
    const title = $(".ell, .block__t > span", el).textContent;
    const text =
      now.first === times.first && now.from === times.from
        ? `${title} ${t("now ends at", "finit maintenant à")} ${hm(now.to)}`
        : `${title} ${t("moved to", "déplacé au")} ${spoken(now.first)}${now.all_day ? "" : `, ${hm(now.from)}`}`;
    change("save", event, { times: now }, { text, near: el.getBoundingClientRect() });
  });
  document.addEventListener("pointercancel", drop);

  /* Clicks, keys and fields */

  const onButton = {
    close: (b) => b.closest("dialog")?.close(),
    full: moreOptions,
    delete: (b) => {
      const card = b.closest(".card-ev");
      const { title, locked } = card.dataset;
      const text = `${title} ${t("deleted", "supprimé")}`;
      const url = card.closest("dialog") ? undefined : data().home;
      change("delete", JSON.parse(card.dataset.ev), {}, { text, url, locked: locked !== undefined });
    },
    tell: (b) => tell([{ ...ref(JSON.parse(b.closest(".card-ev").dataset.ev)), tag: b.dataset.version, cancelled: false, guests: JSON.parse(b.dataset.tell) }]),
    look: async (b) => {
      const { error } = await post("look", JSON.parse(b.dataset.look));
      if (error) return toast(error);
      const card = b.closest(".card-ev");
      const near = card.closest("dialog")?.getBoundingClientRect();
      const label = b.getAttribute("aria-label");
      await refresh();
      if (!near) return;
      await openCard(card.dataset.again);
      const dialog = $("#card");
      if (!phone()) Object.assign(dialog.style, { left: `${near.left}px`, top: `${near.top}px` });
      $$(".sw", dialog).find((s) => s.getAttribute("aria-label") === label)?.focus();
    },
    only: async (b) => {
      const hidden = $$("[data-tick]").map((i) => i.dataset.tick).filter((c) => c !== b.dataset.only);
      const { error } = await post("hidden", { hidden });
      if (error) return toast(error);
      await refresh();
    },
    addReminder: (b) => addReminder(b.form),
    addGuest: (b) => addGuest(b.form),
    remove: (b) => {
      if (b.closest("[data-address]")) b.form.dataset.guests = "changed";
      b.closest(".fline, .guest").remove();
    },
    answer: (b) => {
      const { id, title, who } = b.closest(".invite").dataset;
      const dialog = $("#answer");
      $("[data-answer]", dialog).textContent = b.textContent;
      $("[data-title]", dialog).textContent = title;
      $("[data-who]", dialog).textContent = who;
      const mail = mailer("answer");
      ask(dialog, null, async (form) => {
        const answer = await mail({ id, cal: form.elements.cal.value, answer: b.dataset.answer });
        if (!answer.error) {
          sessionStorage.removeItem(WAITING);
          setTimeout(async () => {
            await refresh();
            toast(t("Answer sent", "Réponse envoyée"));
          });
        }
        return answer;
      });
    },
  };

  document.addEventListener("click", (e) => {
    if (eatClick) {
      e.preventDefault();
      return;
    }
    const { target } = e;
    if (target.matches("dialog.float")) return target.close();
    const button = target.closest("button");
    if (button) {
      const act = Object.keys(onButton).find((k) => k in button.dataset);
      if (act) onButton[act](button);
      return;
    }
    const a = target.closest("a");
    if (!a) {
      if (target.closest(".ev, dialog")) return;
      const slot = target.closest("[data-slot]");
      const cell = target.closest("[data-cell]");
      if (slot) newAt(slot, Math.max(0, Math.min(1410, Math.floor(((e.clientY - slot.getBoundingClientRect().top) / HOUR) * 2) * 30)));
      else if (cell) newDay(cell.dataset.day, cell.getBoundingClientRect());
      return;
    }
    if (!kit.isOurs(e, a)) return;
    const near = a.getBoundingClientRect();
    if ("close" in a.dataset && a.closest("dialog")) a.closest("dialog").close();
    else if ("card" in a.dataset) openCard(a.href, near);
    else if ("cell" in a.dataset && !phone() && $("#quick")) newDay(a.closest("[data-day]").dataset.day, near);
    else if ("new" in a.dataset && !phone() && $("#quick")) newSoon(near);
    else go(a.href);
    e.preventDefault();
  });

  // The button: the next full hour of the day shown.
  function newSoon(near) {
    const { home } = data();
    const day = new URL(home, location).searchParams.get("d");
    const now = clock();
    const from = day === now.day ? Math.min(23, now.hour + 1) * 60 : 540;
    const slot = $(`[data-slot][data-day="${day}"]`);
    if (!slot) return quick({ day, from, to: Math.min(1439, from + +$("#quick").dataset.length), near });
    const scroll = $(".wk__scroll");
    const y = (from / 60) * HOUR;
    if (y < scroll.scrollTop || y > scroll.scrollTop + scroll.clientHeight - 120) scroll.scrollTop = y - 120;
    newAt(slot, from);
  }

  let was = {};
  document.addEventListener("focusin", ({ target }) => {
    if (target.form && ["first", "from"].includes(target.name)) was = { target, value: target.value };
  });

  document.addEventListener("change", async ({ target }) => {
    const { form } = target;
    if ("tick" in target.dataset) {
      const { error } = await post("hidden", { hidden: $$("[data-tick]:not(:checked)").map((i) => i.dataset.tick) });
      if (error) toast(error);
      return refresh();
    }
    if (target.name === "cal" && target.closest(".fact, .frow")) return retile(target);
    if (form?.hasAttribute("data-prefs")) {
      const f = form.elements;
      const { error } = await post("prefs", { week_start: +f.week_start.value, week_numbers: f.week_numbers.checked, length: +f.length.value, reminder: f.reminder.value ? +f.reminder.value : null });
      return toast(error || t("Saved", "Enregistré"));
    }
    if (form?.hasAttribute("data-filters") && target.matches("select")) return form.requestSubmit();
    // The end follows the start.
    if (form && was.target === target && target.value && was.value) {
      const f = form.elements;
      if (target.name === "first" && f.last?.value) f.last.value = addDays(f.last.value, daysTo(was.value, target.value));
      if (target.name === "from" && f.to.value) {
        const to = minutes(f.to.value) + minutes(target.value) - minutes(was.value);
        f.to.value = hm(Math.max(0, Math.min(1439, to)));
      }
      was.value = target.value;
    }
    if (form?.id !== "form") return;
    if (["repeat", "unit"].includes(target.name)) repeatParts(form);
    if (target.name === "all_day") {
      for (const n of ["from", "to"]) form.elements[n].hidden = target.checked;
      // Before a day is not before an hour.
      $("[data-reminders]", form).replaceChildren();
      if (!target.checked) addReminder(form);
    }
  });

  document.addEventListener("input", ({ target }) => {
    if (target.matches("[data-guest]")) suggest(target);
    if (["until", "count"].includes(target.name)) $(`[name=ends][value=${target.name}]`, target.form).checked = true;
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && drag) return drop();
    if (e.key !== "Enter" || !e.target.matches("[data-guest]")) return;
    e.preventDefault();
    addGuest(e.target.form);
  });

  /* What depends on the window and the hour */

  // As many events as each week has room for.
  function fit() {
    const month = $(".month");
    if (!month || phone()) return;
    for (const row of $$(".mrow", month)) {
      const max = Math.max(1, Math.min(12, Math.floor((row.clientHeight - 34) / 23)));
      const cells = $$(".mcell", row).map((cell) => ({ cell, n: +cell.dataset.n, shown: 0 }));
      for (const chip of $$(".mchip", row)) {
        const { x, z, r } = chip.dataset;
        const on = cells.slice(+x, +z + 1);
        chip.hidden = +r >= (on.some((c) => c.n > max) ? max - 1 : max);
        if (!chip.hidden) for (const c of on) c.shown++;
      }
      for (const { cell, n, shown } of cells) {
        const more = $(".more", cell);
        more.hidden = n === shown;
        more.textContent = `${n - shown} ${month.dataset.more}`;
      }
    }
  }

  // A short event keeps its title and drops the lines that have no room.
  function trim() {
    for (const block of $$(".block")) {
      const lines = $$(".block__h", block);
      for (const l of lines) l.hidden = false;
      while (lines.length && (block.scrollHeight > block.clientHeight + 1 || block.scrollWidth > block.clientWidth + 1)) lines.pop().hidden = true;
    }
  }

  function clock() {
    const parts = new Intl.DateTimeFormat("en-CA", { timeZone: data().zone, hourCycle: "h23", year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }).formatToParts();
    const p = Object.fromEntries(parts.map((x) => [x.type, x.value]));
    return { day: `${p.year}-${p.month}-${p.day}`, hour: +p.hour, minute: +p.minute };
  }

  const isIdle = () => !document.hidden && !drag && $("#cal[data-cal]") && !$("#form, dialog[open], .popover:popover-open");
  setInterval(() => {
    const line = $(".nowline");
    if (document.hidden || !line) return;
    const now = clock();
    if (line.parentElement.dataset.day !== now.day) {
      if (isIdle()) refresh();
      return;
    }
    line.className = `nowline h${now.hour} m${now.minute}`;
  }, 60000);
  // Phones change the same calendars.
  document.addEventListener("visibilitychange", () => {
    if (isIdle() && Date.now() - kit.loaded > 60000) refresh();
  });

  const WAITING = "diarium-waiting";
  async function waiting() {
    if (!data().mail) return;
    let known = JSON.parse(sessionStorage.getItem(WAITING) || "{}");
    if (!known.at || Date.now() - known.at > 300000) {
      const answer = await fetch(`${HOME}/invitations/count`).then((r) => r.json()).catch(() => ({}));
      known = { at: Date.now(), n: answer.waiting || 0 };
      sessionStorage.setItem(WAITING, JSON.stringify(known));
    }
    for (const el of $$("[data-waiting]")) el.textContent = known.n || "";
  }

  function ready(scroll) {
    fit();
    const hours = $(".wk__scroll");
    if (hours) hours.scrollTop = scroll ?? HOUR * 7.5;
    trim();
    if ($("#form")) {
      repeatParts($("#form"));
      $("#form [autofocus]")?.focus();
    }
    waiting();
  }

  let resized;
  addEventListener("resize", () => {
    cancelAnimationFrame(resized);
    resized = requestAnimationFrame(() => {
      fit();
      trim();
    });
  });
  ready();
})();
