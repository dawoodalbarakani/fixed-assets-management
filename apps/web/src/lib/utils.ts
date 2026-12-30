import { clsx, type ClassValue } from 'clsx'
import { twMerge } from 'tailwind-merge'
export function cn(...inputs: ClassValue[]) { return twMerge(clsx(inputs)) }
export function formatMoney(value: number, currency: string) {
  try { return new Intl.NumberFormat('en-US', { style: 'currency', currency, maximumFractionDigits: 0 }).format(value) }
  catch { return new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 }).format(value) + ' ' + currency }
}
export function formatDate(value: string) { return new Intl.DateTimeFormat('en-GB', { day: '2-digit', month: 'short', year: 'numeric' }).format(new Date(value + 'T00:00:00')) }
export function initials(value: string) { return value.split(/\s+/).map(x => x[0]).slice(0, 2).join('').toUpperCase() }
