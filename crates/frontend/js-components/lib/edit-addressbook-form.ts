import { html, LitElement } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { escapeXml } from ".";
import { alertBox, field, frame, reason, reloadWith, textField, t } from "./penates.ts";

@customElement("edit-addressbook-form")
export class EditAddressbookForm extends LitElement {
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
  description: string = ''

  reset(e: Event) {
    (e.target as HTMLDialogElement).querySelector('form')?.reset()
    this.error = ''
  }

  override render() {
    return frame({
      id: this.dialogId, title: t("Edit address book", "Modifier le carnet d'adresses"), submit: t("Save", "Enregistrer"),
      onSubmit: e => this.submit(e), onClose: e => this.reset(e),
      body: html`
        ${alertBox(this.error)}
        ${textField(t("Name", "Nom"), 'name', this.displayname)}
        ${textField(t("Description (optional)", "Description (facultative)"), 'description', this.description)}`,
    })
  }

  async submit(e: SubmitEvent) {
    e.preventDefault()
    const form = e.target as HTMLFormElement
    this.displayname = field(form, 'name')
    this.description = field(form, 'description')
    if (!this.displayname) {
      this.error = t("Give it a name.", "Donnez-lui un nom.")
      return
    }
    let response = await fetch(`/carddav/principal/${this.principal}/${this.addr_id}`, {
      method: 'PROPPATCH',
      headers: {
        'Content-Type': 'application/xml'
      },
      body: `
      <propertyupdate xmlns="DAV:" xmlns:CARD="urn:ietf:params:xml:ns:carddav">
        <set>
          <prop>
            <displayname>${escapeXml(this.displayname)}</displayname>
            ${this.description ? `<CARD:addressbook-description>${escapeXml(this.description)}</CARD:addressbook-description>` : ''}
          </prop>
        </set>
        <remove>
          <prop>
            ${!this.description ? '<CARD:addressbook-description />' : ''}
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
    'edit-addressbook-form': EditAddressbookForm
  }
}
