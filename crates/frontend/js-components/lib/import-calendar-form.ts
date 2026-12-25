import { html, LitElement, nothing } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { escapeXml } from ".";
import { alertBox, field, frame, icon, LIMIT_MB, ownerField, reason, reloadWith, textField, t } from "./penates.ts";

@customElement("import-calendar-form")
export class ImportCalendarForm extends LitElement {
  protected override createRenderRoot() {
    return this
  }

  @property({ attribute: 'dialog-id' })
  dialogId: string
  @state()
  error: string = ''
  @property()
  user: string = ''
  @state()
  file: File | null = null
  @state()
  busy: boolean = false
  name: string = ''

  reset(e: Event) {
    (e.target as HTMLDialogElement).querySelector('form')?.reset()
    this.file = null
    this.name = ''
    this.error = ''
  }

  tooLarge() {
    return this.file && this.file.size > LIMIT_MB * 1e6
  }

  async choose(e: Event) {
    this.error = ''
    this.file = (e.target as HTMLInputElement).files?.[0] ?? null
    this.name = ''
    if (this.file && this.file.size <= LIMIT_MB * 1e6) {
      this.name = (await this.file.text()).match(/^X-WR-CALNAME[^:\r\n]*:(.*)$/m)?.[1].trim() ?? ''
    }
    if (this.tooLarge()) {
      this.error = t(
        `${this.file.name} is ${(this.file.size / 1e6).toFixed(1)} MB, and Diarium takes files up to ${LIMIT_MB} MB. Export one calendar at a time and import each file.`,
        `${this.file.name} fait ${(this.file.size / 1e6).toFixed(1).replace('.', ',')} Mo, et Diarium accepte les fichiers jusqu'à ${LIMIT_MB} Mo. Exportez un seul agenda à la fois et importez chaque fichier.`,
      )
    }
    this.requestUpdate()
    await this.updateComplete
    const input = this.querySelector<HTMLInputElement>('input[name=name]')
    if (input && this.name) input.value = this.name
  }

  override render() {
    return frame({
      id: this.dialogId, title: t("Import a calendar", "Importer un agenda"), submit: t("Import", "Importer"), disabled: !this.file || this.tooLarge() || this.busy,
      onSubmit: e => this.submit(e), onClose: e => this.reset(e),
      body: html`
        ${alertBox(this.error)}
        <label class="file">${icon('file-up')}<span><strong>${t("Choose an .ics file", "Choisir un fichier .ics")}</strong><span class="help">${t(`Up to ${LIMIT_MB} MB`, `Jusqu'à ${LIMIT_MB} Mo`)}</span>
          <input type="file" accept="text/calendar,.ics" @change=${e => this.choose(e)}></span></label>
        ${textField(t("Name", "Nom"), 'name', '', t("Filled in from the file when it has one.", "Repris du fichier quand il en a un."))}
        ${ownerField(this.user)}
        <p class="note">${icon('info')}<span>${t("This always makes a new calendar. It never changes one you already have.", "Ceci crée toujours un nouvel agenda, sans jamais modifier ceux que vous avez déjà.")}</span></p>`,
    })
  }

  async submit(e: SubmitEvent) {
    e.preventDefault()
    if (!this.file || this.tooLarge()) return
    const form = e.target as HTMLFormElement
    const name = field(form, 'name')
    const url = `/caldav/principal/${field(form, 'owner')}/${self.crypto.randomUUID()}`
    this.busy = true
    const response = await fetch(url, {
      method: 'IMPORT',
      headers: { 'Content-Type': 'text/calendar' },
      body: this.file,
    })
    if (response.status >= 400) {
      this.error = await reason(response)
      this.busy = false
      return
    }
    if (name) {
      const named = await fetch(url, {
        method: 'PROPPATCH',
        headers: { 'Content-Type': 'application/xml' },
        body: `<propertyupdate xmlns="DAV:"><set><prop><displayname>${escapeXml(name)}</displayname></prop></set></propertyupdate>`
      })
      if (named.status >= 400) console.error('naming the import failed', named.status)
    }
    reloadWith(name ? `${name} ${t("imported", "importé")}` : t("Imported", "Importé"))
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'import-calendar-form': ImportCalendarForm
  }
}
