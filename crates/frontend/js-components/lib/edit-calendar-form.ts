import { html, LitElement } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { escapeXml } from ".";
import { getTimezones } from "./timezones.ts";
import { alertBox, colorField, field, frame, holdsField, reason, reloadWith, textField, timezoneField, t } from "./penates.ts";

@customElement("edit-calendar-form")
export class EditCalendarForm extends LitElement {
  protected override createRenderRoot() {
    return this
  }

  @property({ attribute: 'dialog-id' })
  dialogId: string
  @state()
  error: string = ''
  @property()
  principal: string
  @property()
  cal_id: string
  @property()
  displayname: string = ''
  @property()
  description: string = ''
  @property()
  timezone_id: string = ''
  @property()
  color: string = ''
  @property({
    converter: {
      fromAttribute: (value, _type) => new Set(value ? JSON.parse(value) : []),
      toAttribute: (value, _type) => JSON.stringify(value)
    }
  })
  components: Set<string> = new Set()
  // Subscriptions and birthday calendars have no components or time zone to edit.
  @property({ type: Boolean })
  plain: boolean = false
  @state()
  picked: string | null = null
  @state()
  timezones: Array<String> = []

  constructor() {
    super()
    getTimezones().then(timezones => this.timezones = timezones)
  }

  reset(e: Event) {
    (e.target as HTMLDialogElement).querySelector('form')?.reset()
    this.picked = null
    this.error = ''
  }

  override render() {
    return frame({
      id: this.dialogId, title: t("Edit calendar", "Modifier l'agenda"), submit: t("Save", "Enregistrer"),
      onSubmit: e => this.submit(e), onClose: e => this.reset(e),
      body: html`
        ${alertBox(this.error)}
        ${textField(t("Name", "Nom"), 'name', this.displayname)}
        ${textField(t("Description (optional)", "Description (facultative)"), 'description', this.description)}
        ${colorField(this.picked ?? this.color, hex => this.picked = hex)}
        ${this.plain ? html`${holdsField(this.components)}${timezoneField(this.timezones, this.timezone_id)}` : ''}`,
    })
  }

  async submit(e: SubmitEvent) {
    e.preventDefault()
    const form = e.target as HTMLFormElement
    this.displayname = field(form, 'name')
    this.description = field(form, 'description')
    if (this.plain) {
      this.timezone_id = field(form, 'tz')
      this.components = new Set(new FormData(form).getAll('comp') as string[])
    }
    this.color = this.picked ?? this.color
    if (!this.displayname) {
      this.error = t("Give it a name.", "Donnez-lui un nom.")
      return
    }
    if (!this.components.size) {
      this.error = t("Choose at least one thing it can hold.", "Choisissez au moins une chose qu'il peut contenir.")
      return
    }
    let response = await fetch(`/caldav/principal/${this.principal}/${this.cal_id}`, {
      method: 'PROPPATCH',
      headers: {
        'Content-Type': 'application/xml'
      },
      body: `
      <propertyupdate xmlns="DAV:" xmlns:CAL="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.timezone_id ? `<CAL:calendar-timezone-id>${escapeXml(this.timezone_id)}</CAL:calendar-timezone-id>` : ''}
            ${this.description ? `<CAL:calendar-description>${escapeXml(this.description)}</CAL:calendar-description>` : ''}
            ${this.color ? `<ICAL:calendar-color>${escapeXml(this.color)}</ICAL:calendar-color>` : ''}
            <CAL:supported-calendar-component-set>
              ${Array.from(this.components.keys()).map(comp => `<CAL:comp name="${escapeXml(comp)}" />`).join('\n')}
            </CAL:supported-calendar-component-set>
          </prop>
        </set>
        <remove>
          <prop>
            ${!this.timezone_id ? `<CAL:calendar-timezone-id />` : ''}
            ${!this.description ? '<CAL:calendar-description />' : ''}
            ${!this.color ? '<ICAL:calendar-color />' : ''}
          </prop>
        </remove>
      </propertyupdate>
      `
    })

    if (response.status >= 400) {
      this.error = await reason(response)
      return
    }
    reloadWith(t("Saved", "Enregistré"))
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'edit-calendar-form': EditCalendarForm
  }
}
