import { html, LitElement } from "lit";
import { customElement, property, state } from "lit/decorators.js";
import { alertBox, field, frame, icon, reason, textField, t } from "./penates.ts";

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
      this.error = t("Give it a name.", "Donne-lui un nom.")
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
    button.querySelector('span').textContent = t("Copied", "Copié")
  }

  secret(label: string, value: string) {
    return html`<div class="field"><span class="field__label">${label}</span><div class="copy"><code>${value}</code>
      <button class="btn btn--ghost" type="button" @click=${e => this.copy(e, value)}>${icon('copy')}<span>${t("Copy", "Copier")}</span></button></div></div>`
  }

  override render() {
    return html`
      ${frame({
        id: 'new-token', title: t("New app password", "Nouveau mot de passe d'application"), submit: t("Create password", "Créer le mot de passe"),
        onSubmit: e => this.onSubmit(e),
        onClose: e => { (e.target as HTMLDialogElement).querySelector('form')?.reset(); this.error = '' },
        body: html`${alertBox(this.error)}${textField(t("Device or app", "Appareil ou application"), 'name', '', t("So you can tell it apart later.", "Pour le reconnaître plus tard."), t("Thunderbird on the laptop", "Thunderbird sur le portable"))}`,
      })}
      <dialog class="dialog" id="token-secret" closedby="none" aria-labelledby="token-secret-title" @cancel=${e => e.preventDefault()}>
        <div class="dialog__head"><h2 class="dialog__title" id="token-secret-title">${t("Copy your app password now", "Copie ton mot de passe d'application maintenant")}</h2></div>
        <div class="dialog__body"><div class="form">
          <p class="muted">${t(`You won't see it again. If you lose it, disconnect ${this.name} and make another.`, `Il ne s'affichera plus. Si tu le perds, déconnecte ${this.name} et crées-en un autre.`)}</p>
          ${this.secret(t("App password", "Mot de passe d'application"), this.token)}
          ${this.secret(t("User name", "Nom d'utilisateur"), this.user)}
        </div></div>
        <div class="dialog__actions"><button class="btn btn--primary" type="button" @click=${() => location.reload()}>${t("I've copied it", "Je l'ai copié")}</button></div>
      </dialog>`
  }
}
