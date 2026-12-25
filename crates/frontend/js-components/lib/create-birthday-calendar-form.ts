import { html, LitElement } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { escapeXml } from ".";
import { alertBox, colorField, field, frame, reason, reloadWith, textField, t } from "./penates.ts";

@customElement("create-birthday-calendar-form")
export class CreateBirthdayCalendarForm extends LitElement {
  protected override createRenderRoot() {
    return this
  }

  @property({ attribute: 'dialog-id' })
  dialogId: string
  @state()
  error: string = ''
  @property()
  principal: string = ''
  @property()
  addr_id: string = ''
  @property()
  displayname: string = ''
  @property()
  book: string = ''

  description: string = ''
  @state()
  color: string = '#ff2d55'

  reset(e: Event) {
    (e.target as HTMLDialogElement).querySelector('form')?.reset()
    this.color = '#ff2d55'
    this.error = ''
  }

  override render() {
    return frame({
      id: this.dialogId, title: t("Make a birthday calendar", "Créer un agenda d'anniversaires"), submit: t("Create calendar", "Créer l'agenda"),
      onSubmit: e => this.submit(e), onClose: e => this.reset(e),
      body: html`
        ${alertBox(this.error)}
        <p class="muted">${t(`Birthdays and anniversaries from ${this.book} appear in it. It is read only and follows the address book.`, `Les anniversaires du carnet ${this.book} y apparaissent. Il est en lecture seule et suit le carnet d'adresses.`)}</p>
        ${textField(t("Name", "Nom"), 'name', this.displayname)}
        ${colorField(this.color, hex => this.color = hex)}`,
    })
  }

  async submit(e: SubmitEvent) {
    e.preventDefault()
    this.displayname = field(e.target as HTMLFormElement, 'name')
    if (!this.displayname) {
      this.error = t("Give it a name.", "Donnez-lui un nom.")
      return
    }

    // Short-term fix to ensure that calendars have a well-defined order
    // See https://github.com/lennart-k/rustical/issues/189
    // Would probably be nice in the future to have some drag-and-drop functionality for ordering or at least some fields
    const order = Math.floor(Math.random() * 5000)

    let response = await fetch(`/caldav/principal/${this.principal}/_birthdays_${this.addr_id}`, {
      method: 'MKCOL',
      headers: {
        'Content-Type': 'application/xml'
      },
      body: `
      <mkcol xmlns="DAV:" xmlns:CAL="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.description ? `<CAL:calendar-description>${escapeXml(this.description)}</CAL:calendar-description>` : ''}
            ${this.color ? `<ICAL:calendar-color>${escapeXml(this.color)}</ICAL:calendar-color>` : ''}
            <ICAL:calendar-order>${order}</ICAL:calendar-order>
            <CAL:supported-calendar-component-set>
              <CAL:comp name="VEVENT" />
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
    'create-birthday-calendar-form': CreateBirthdayCalendarForm
  }
}
