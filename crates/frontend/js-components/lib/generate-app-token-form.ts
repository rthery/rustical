import { html, LitElement } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { alertBox, field, frame, icon, reason, textField } from "./penates.ts";

@customElement("generate-app-token-form")
export class GenerateAppTokenForm extends LitElement {
  protected override createRenderRoot() {
    return this
  }

  @property()
  user: string = ''
  @state()
  token: string = ''
  @state()
  error: string = ''
  name: string = ''

  async onSubmit(e: SubmitEvent) {
    e.preventDefault()
    const form = e.target as HTMLFormElement
    this.name = field(form, 'name')
    if (!this.name) {
      this.error = 'Give it a name.'
      return
    }
    const res = await fetch(`/frontend/user/${this.user}/app_token`, {
      method: 'POST',
      body: new URLSearchParams({ name: this.name }),
    })
    if (!res.ok) {
      this.error = await reason(res)
      return
    }
    this.token = await res.text()
    this.querySelector<HTMLDialogElement>('#new-token')?.close()
    await this.updateComplete
    this.querySelector<HTMLDialogElement>('#token-secret')?.showModal()
  }

  async copy(e: Event, text: string) {
    const button = e.currentTarget as HTMLButtonElement
    await navigator.clipboard.writeText(text)
    button.querySelector('span').textContent = 'Copied'
  }

  secret(label: string, value: string) {
    return html`<div class="field"><span class="field__label">${label}</span><div class="copy"><code>${value}</code>
      <button class="btn btn--ghost" type="button" @click=${e => this.copy(e, value)}>${icon('copy')}<span>Copy</span></button></div></div>`
  }

  override render() {
    return html`
      ${frame({
        id: 'new-token', title: 'New app token', submit: 'Create token',
        onSubmit: e => this.onSubmit(e),
        onClose: e => { (e.target as HTMLDialogElement).querySelector('form')?.reset(); this.error = '' },
        body: html`${alertBox(this.error)}${textField('Device or app', 'name', '', 'So you can tell it apart later.', 'Thunderbird on the laptop')}`,
      })}
      <dialog class="dialog" id="token-secret" closedby="none" aria-labelledby="token-secret-title" @cancel=${e => e.preventDefault()}>
        <div class="dialog__head"><h2 class="dialog__title" id="token-secret-title">Copy your token now</h2></div>
        <div class="dialog__body"><div class="form">
          <p class="muted">You won't see the token for ${this.name} again. If you lose it, revoke it and make another.</p>
          ${this.secret('App token', this.token)}
          ${this.secret('User name', this.user)}
        </div></div>
        <div class="dialog__actions"><button class="btn btn--primary" type="button" @click=${() => location.reload()}>I've copied it</button></div>
      </dialog>`
  }
}
