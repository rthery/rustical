// Shared markup of the dialogs, on the classes of penates.css.
import { html, nothing, svg, TemplateResult } from "lit";

/** The text in the language of the page. */
export const t = (en: string, fr: string) => document.documentElement.lang.startsWith("fr") ? fr : en

const data = document.getElementById("diarium-data")
export const ICONS = data?.dataset.icons ?? ''
export const LIMIT_MB = Number(data?.dataset.limit ?? 4)
if (data?.dataset.user) window.rusticalUser = JSON.parse(data.dataset.user)

export const icon = (name: string) => html`<svg class="icon" aria-hidden="true">${svg`<use href="${ICONS}#${name}"></use>`}</svg>`

export function alertBox(message: string) {
  return message ? html`<div class="alert" role="alert">${icon('triangle-exclamation-point')}<div class="alert__body">${message}</div></div>` : nothing
}

export function frame(o: {
  id: string, title: string, submit: string, body: TemplateResult, disabled?: boolean,
  onSubmit: (e: SubmitEvent) => void, onClose: (e: Event) => void,
}) {
  return html`
    <dialog class="dialog" id=${o.id} aria-labelledby="${o.id}-title" @close=${o.onClose}>
      <div class="dialog__head">
        <h2 class="dialog__title" id="${o.id}-title">${o.title}</h2>
        <button class="icon-btn" type="button" commandfor=${o.id} command="close" aria-label=${t("Close", "Fermer")}>${icon('x')}</button>
      </div>
      <form novalidate @submit=${o.onSubmit}>
        <div class="dialog__body"><div class="form">${o.body}</div></div>
        <div class="dialog__actions">
          <button class="btn btn--ghost" type="button" commandfor=${o.id} command="close">${t("Cancel", "Annuler")}</button>
          <button class="btn btn--primary" type="submit" ?disabled=${o.disabled}>${o.submit}</button>
        </div>
      </form>
    </dialog>`
}

export function textField(label: string, name: string, value = '', help: string | typeof nothing = nothing, placeholder = '') {
  return html`<label class="field"><span class="field__label">${label}</span>
    <input class="text-field" name=${name} ?autofocus=${name === 'name'} .defaultValue=${value} placeholder=${placeholder}>
    ${help === nothing ? nothing : html`<span class="field__help">${help}</span>`}</label>`
}

export function ownerField(user: string) {
  const groups = window.rusticalUser.memberships
  return html`<label class="field"><span class="field__label">${t("Belongs to", "Appartient à")}</span><span class="select-wrap">
    <select class="select" name="owner"><option value=${user}>${t("You", "Toi")}</option>
      ${groups.map(g => html`<option value=${g}>${g}${t(", shared with the group", ", partagé avec le groupe")}</option>`)}
    </select></span><span class="field__help">${t("You can't change this later.", "Impossible à changer plus tard.")}</span></label>`
}

// Apple's calendar colors (same list in src/penates/mod.rs).
const COLORS: Array<[string, string, string]> = [
  ['Red', '#ff3b30', 'Rouge'], ['Orange', '#ff9500', 'Orange'], ['Yellow', '#ffcc00', 'Jaune'], ['Green', '#34c759', 'Vert'],
  ['Teal', '#30b0c7', 'Turquoise'], ['Blue', '#007aff', 'Bleu'], ['Indigo', '#5856d6', 'Indigo'], ['Purple', '#af52de', 'Violet'],
  ['Pink', '#ff2d55', 'Rose'], ['Brown', '#a2845e', 'Marron'], ['Gray', '#8e8e93', 'Gris'], ['None', '', 'Aucune'],
]

const rgb = (hex: string) => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16))

// The English name, which the swatch classes use.
export function colorName(color: string): string {
  if (!/^#[0-9a-f]{6}/i.test(color)) return 'None'
  const want = rgb(color)
  const distance = (hex: string) => rgb(hex).reduce((sum, c, i) => sum + (c - want[i]) ** 2, 0)
  return COLORS.filter(([, hex]) => hex).reduce((a, b) => distance(b[1]) < distance(a[1]) ? b : a)[0]
}

// `value` stays exactly what an app set until another swatch is picked.
export function colorField(value: string, pick: (hex: string) => void) {
  const current = colorName(value)
  return html`<fieldset><legend class="field__label">${t("Color in calendar apps", "Couleur dans les applications")}</legend><div class="swatches">
    ${COLORS.map(([name, hex, fr]) => html`<button type="button" class="swatch swatch--${name.toLowerCase()}"
      aria-pressed=${String(name === current)} @click=${() => pick(hex)}><i></i>${t(name, fr)}</button>`)}
  </div></fieldset>`
}

export function holdsField(components: Set<string>) {
  const all = [["VEVENT", t("Events", "Événements")], ["VTODO", t("Tasks", "Tâches")], ["VJOURNAL", t("Journal entries", "Entrées de journal")]]
  return html`<fieldset><legend class="field__label">${t("Can hold", "Peut contenir")}</legend><div class="checks">
    ${all.map(([id, label]) => html`<label class="check-row">
      <input class="checkbox" type="checkbox" name="comp" value=${id} .defaultChecked=${components.has(id)}>${label}</label>`)}
  </div></fieldset>`
}

export function timezoneField(timezones: Array<String>, selected: string) {
  return html`<label class="field"><span class="field__label">${t("Time zone", "Fuseau horaire")}</span><span class="select-wrap">
    <select class="select" name="tz">
      <option value="">${t("No time zone", "Aucun fuseau horaire")}</option>
      ${timezones.map(tz => html`<option value=${tz} .defaultSelected=${tz === selected}>${tz}</option>`)}
    </select></span><span class="field__help">${t("Used for events that don't name one.", "Pour les événements qui n'en indiquent pas.")}</span></label>`
}

export const more = (body: TemplateResult) => html`<details class="tech"><summary>${icon('chevron-right')}${t("More options", "Plus d'options")}</summary><div class="form">${body}</div></details>`

export const field = (form: HTMLFormElement, name: string) => String(new FormData(form).get(name) ?? '').trim()

// The server's reason when it gives one as plain text.
export async function reason(response: Response): Promise<string> {
  if (response.status === 413) return t(`The file is too large. Diarium takes files up to ${LIMIT_MB} MB.`, `Le fichier est trop gros. Diarium accepte les fichiers jusqu'à ${LIMIT_MB} Mo.`)
  const text = (await response.text()).trim()
  if (text && !text.startsWith('<') && text.length < 300) return text
  return t(`That didn't work (error ${response.status}).`, `Ça n'a pas marché (erreur ${response.status}).`)
}

export function reloadWith(toast: string) {
  sessionStorage.setItem('diarium-toast', JSON.stringify({ text: toast }))
  window.location.reload()
}
