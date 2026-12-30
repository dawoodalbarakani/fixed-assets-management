import { useState, type FormEvent } from 'react'
import { Command, KeyRound, ShieldCheck, AlertCircle } from 'lucide-react'
import { Button, Input } from '@/components/ui/primitives'
import { login, setToken } from '@/lib/api'

export function TokenGate() {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    setError('')
    setLoading(true)
    try {
      const session = await login(username.trim(), password)
      setToken(session.access_token)
      window.location.reload()
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Unable to sign in.')
    } finally {
      setLoading(false)
    }
  }
  return <div className="mx-auto flex min-h-[65vh] max-w-lg items-center justify-center">
    <div className="w-full rounded-xl border bg-card p-7 shadow-sm">
      <div className="mb-5 grid size-11 place-items-center rounded-xl bg-primary text-primary-foreground"><Command size={22}/></div>
      <div className="text-xs font-semibold uppercase tracking-widest text-primary">Momken EFAM</div>
      <h1 className="mt-2 text-2xl font-semibold tracking-tight">Sign in to your workspace</h1>
      <p className="mt-2 text-sm leading-relaxed text-muted-foreground">Use your EFAM account. Your role and branch permissions are checked by the API on every request.</p>
      <form className="mt-6 space-y-3" onSubmit={submit}>
        <label className="block space-y-1.5 text-xs font-medium"><span>Username</span><Input required minLength={3} maxLength={64} value={username} onChange={e => setUsername(e.target.value)} placeholder="your.username" autoComplete="username"/></label>
        <label className="block space-y-1.5 text-xs font-medium"><span>Password</span><div className="relative"><KeyRound className="absolute left-3 top-2.5 text-muted-foreground" size={16}/><Input className="pl-9" required type="password" value={password} onChange={e => setPassword(e.target.value)} placeholder="Your password" autoComplete="current-password"/></div></label>
        {error && <div role="alert" className="flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/5 p-3 text-xs text-destructive"><AlertCircle size={15} className="mt-0.5 shrink-0"/>{error}</div>}
        <Button className="w-full" type="submit" disabled={loading || !username.trim() || !password}>{loading ? 'Signing in…' : 'Sign in securely'}</Button>
      </form>
      <div className="mt-5 flex items-center gap-2 border-t pt-4 text-[11px] text-muted-foreground"><ShieldCheck size={14} className="text-emerald-600"/> Session token is held in this browser session and expires after eight hours.</div>
    </div>
  </div>
}