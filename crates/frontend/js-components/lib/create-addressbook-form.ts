import { html, LitElement } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { escapeXml } from ".";
import { alertBox, field, frame, ownerField, reason, reloadWith, textField } from "./penates.ts";

@customElement("create-addressbook-form")
export class CreateAddressbookForm extends LitElement {
  protected override createRenderRoot() {
    return this
  }

  @property({ attribute: 'dialog-id' })
  dialogId: string
  @state()
  error: string = ''
  @property()
  user: string = ''

  principal: string = ''
  addr_id: string = ''
  displayname: string = ''
  description: string = ''

  reset(e: Event) {
    (e.target as HTMLDialogElement).querySelector('form')?.reset()
    this.error = ''
  }

  override render() {
    return frame({
      id: this.dialogId, title: 'New address book', submit: 'Create address book',
      onSubmit: e => this.submit(e), onClose: e => this.reset(e),
      body: html`
        ${alertBox(this.error)}
        ${textField('Name', 'name', '', undefined, 'Family')}
        ${ownerField(this.user)}
        ${textField('Description (optional)', 'description')}`,
    })
  }

  async submit(e: SubmitEvent) {
    e.preventDefault()
    const form = e.target as HTMLFormElement
    this.principal = field(form, 'owner')
    this.addr_id = self.crypto.randomUUID()
    this.displayname = field(form, 'name')
    this.description = field(form, 'description')
    if (!this.displayname) {
      this.error = 'Give it a name.'
      return
    }
    let response = await fetch(`/carddav/principal/${this.principal || this.user}/${this.addr_id}`, {
      method: 'MKCOL',
      headers: {
        'Content-Type': 'application/xml'
      },
      body: `
      <mkcol xmlns="DAV:" xmlns:CARD="urn:ietf:params:xml:ns:carddav">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.description ? `<CARD:addressbook-description>${escapeXml(this.description)}</CARD:addressbook-description>` : ''}
          </prop>
        </set>
      </mkcol>
      `

    })

    if (response.status >= 400) {
      this.error = await reason(response)
      return
    }
    reloadWith(`${this.displayname} created`)
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'create-addressbook-form': CreateAddressbookForm
  }
}
