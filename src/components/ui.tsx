import * as Dialog from '@radix-ui/react-dialog';
import { AlertCircle, Check, CheckCircle2, Circle, LoaderCircle, X, XCircle, Inbox } from 'lucide-react';
import { cloneElement, isValidElement, type ButtonHTMLAttributes, type ReactNode, type ReactElement } from 'react';
import type { RunStatus } from '../core/models';
import { statusLabels } from '../core/format';
export function Button({ children, variant = 'secondary', busy, className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: 'primary' | 'secondary' | 'ghost' | 'danger'; busy?: boolean }) {
  return <button {...props} className={['btn', 'btn-' + variant, className].join(' ')} disabled={props.disabled || busy}>{busy && <LoaderCircle size={15} className="spin" />}{children}</button>;
}
const icons = { running: LoaderCircle, queued: Circle, success: CheckCircle2, failed: XCircle, cancelled: XCircle };
export function Status({ status, label = true }: { status: RunStatus; label?: boolean }) { const Icon = icons[status]; return <span className={'status status-' + status}><Icon size={14} className={status === 'running' ? 'spin' : ''} />{label && statusLabels[status]}</span>; }
export function Modal({ title, description, children, onClose, wide = false }: { title: string; description?: string; children: ReactNode; onClose: () => void; wide?: boolean }) {
  return <Dialog.Root open onOpenChange={open => !open && onClose()}><Dialog.Portal><Dialog.Overlay className="overlay" /><Dialog.Content className={'modal ' + (wide ? 'modal-wide' : '')}><div className="modal-heading"><div><Dialog.Title>{title}</Dialog.Title><Dialog.Description>{description ?? '管理工作台配置'}</Dialog.Description></div><Dialog.Close asChild><button className="icon-btn" aria-label="关闭"><X size={19} /></button></Dialog.Close></div>{children}</Dialog.Content></Dialog.Portal></Dialog.Root>;
}
export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) { return <label className="field"><span>{label}</span>{isValidElement(children) ? cloneElement(children as ReactElement<Record<string, unknown>>, { 'aria-label': (children.props as Record<string, unknown>)['aria-label'] ?? label }) : children}{hint && <small>{hint}</small>}</label>; }
export function Empty({ title, description, action, icon }: { title: string; description: string; action?: ReactNode; icon?: ReactNode }) { return <div className="empty"><div className="empty-icon">{icon ?? <Inbox size={25} />}</div><h3>{title}</h3><p>{description}</p>{action}</div>; }
export function ErrorNote({ error }: { error: string }) { return error ? <div role="alert" className="error-note"><AlertCircle size={16} /><span>{error}</span></div> : null; }
export function CheckToggle({ checked, onChange, label, disabled = false }: { checked: boolean; onChange: (value: boolean) => void; label: string; disabled?: boolean }) { return <button type="button" role="switch" aria-checked={checked} aria-label={label} disabled={disabled} className={'toggle ' + (checked ? 'on' : '')} onClick={() => onChange(!checked)}><span>{checked && <Check size={10} />}</span></button>; }
