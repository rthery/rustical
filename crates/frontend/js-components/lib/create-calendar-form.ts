import { html, LitElement } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { escapeXml } from ".";
import { getTimezones } from "./timezones.ts";
import { alertBox, colorField, field, frame, holdsField, icon, more, ownerField, reason, reloadWith, textField, timezoneField, t } from "./penates.ts";

@customElement("create-calendar-form")
export class CreateCalendarForm extends LitElement {
  protected override createRenderRoot() {
    return this
  }

  @property({ attribute: 'dialog-id' })
  dialogId: string
  @state()
  error: string = ''
  @property()
  user: string = ''

  principal: string
  cal_id: string
  displayname: string
  description: string
  timezone_id: string
  subscriptionUrl: string | null
  components: Set<string>
  @state()
  color: string = '#007aff'
  @state()
  isSubscription: boolean = false
  @state()
  timezones: Array<String> = []

  constructor() {
    super()
    getTimezones().then(timezones => this.timezones = timezones)
  }

  reset(e: Event) {
    (e.target as HTMLDialogElement).querySelector('form')?.reset()
    this.color = '#007aff'
    this.isSubscription = false
    this.error = ''
  }

  override render() {
    const kind = (subscription: boolean, glyph: string, label: string) => html`<button type="button"
      aria-pressed=${String(this.isSubscription === subscription)}
      @click=${() => { this.isSubscription = subscription; this.error = '' }}>${icon(glyph)}${label}</button>`
    return frame({
      id: this.dialogId, title: t("New calendar", "Nouvel agenda"), submit: this.isSubscription ? t("Subscribe", "S'abonner") : t("Create calendar", "Créer l'agenda"),
      onSubmit: e => this.submit(e), onClose: e => this.reset(e),
      body: html`
        ${alertBox(this.error)}
        <div class="seg seg--2" role="group" aria-label="Type">${kind(false, 'calendar', t("Calendar", "Agenda"))}${kind(true, 'globe', t("Subscription", "Abonnement"))}</div>
        <div ?hidden=${!this.isSubscription}>${textField(t("Calendar address", "Adresse de l'agenda"), 'url', '', t("A link to an .ics file. Your apps download the events from it.", "Un lien vers un fichier .ics. Vos applications y prennent les événements."), 'https://')}</div>
        ${textField(t("Name", "Nom"), 'name', '', undefined, this.isSubscription ? t("School holidays", "Vacances scolaires") : t("Sports club", "Club de sport"))}
        ${ownerField(this.user)}
        ${textField(t("Description (optional)", "Description (facultative)"), 'description')}
        ${colorField(this.color, hex => this.color = hex)}
        ${more(html`${holdsField(new Set(['VEVENT', 'VTODO']))}${timezoneField(this.timezones, Intl.DateTimeFormat().resolvedOptions().timeZone)}`)}`,
    })
  }

  async submit(e: SubmitEvent) {
    e.preventDefault()
    const form = e.target as HTMLFormElement
    this.principal = field(form, 'owner')
    this.cal_id = self.crypto.randomUUID()
    this.displayname = field(form, 'name')
    this.description = field(form, 'description')
    this.timezone_id = field(form, 'tz')
    this.subscriptionUrl = this.isSubscription ? field(form, 'url') : null
    this.components = new Set(new FormData(form).getAll('comp') as string[])
    if (!this.displayname) {
      this.error = t("Give it a name.", "Donnez-lui un nom.")
      return
    }
    if (!this.components.size) {
      this.error = t("Choose at least one thing it can hold.", "Choisissez au moins une chose qu'il peut contenir.")
      return
    }
    if (this.isSubscription && !/^https:\/\/./.test(this.subscriptionUrl)) {
      this.error = t("The address must start with https://", "L'adresse doit commencer par https://")
      return
    }

    // Short-term fix to ensure that calendars have a well-defined order
    // See https://github.com/lennart-k/rustical/issues/189
    // Would probably be nice in the future to have some drag-and-drop functionality for ordering or at least some fields
    const order = Math.floor(Math.random() * 5000)

    let response = await fetch(`/caldav/principal/${this.principal || this.user}/${this.cal_id}`, {
      method: 'MKCOL',
      headers: {
        'Content-Type': 'application/xml'
      },
      body: `
      <mkcol xmlns="DAV:" xmlns:CAL="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.timezone_id ? `<CAL:calendar-timezone-id>${escapeXml(this.timezone_id)}</CAL:calendar-timezone-id>` : ''}
            ${this.description ? `<CAL:calendar-description>${escapeXml(this.description)}</CAL:calendar-description>` : ''}
            ${this.color ? `<ICAL:calendar-color>${escapeXml(this.color)}</ICAL:calendar-color>` : ''}
            <ICAL:calendar-order>${order}</ICAL:calendar-order>
            ${(this.isSubscription && this.subscriptionUrl) ? `<CS:source><href>${escapeXml(this.subscriptionUrl)}</href></CS:source>` : ''}
            <CAL:supported-calendar-component-set>
              ${Array.from(this.components.keys()).map(comp => `<CAL:comp name="${escapeXml(comp)}" />`).join('\n')}
            </CAL:supported-calendar-component-set>
          </prop>
        </set>
      </mkcol>
      `
    })

    if (response.status >= 400) {
      this.error = await reason(response)
      return
    }
    reloadWith(`${this.displayname} ${t("created", "créé")}`)
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'create-calendar-form': CreateCalendarForm
  }
}
