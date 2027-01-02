import type { LoanStep, RepaymentKind } from '@/types/api'

export const REPAYMENT_KINDS: readonly RepaymentKind[] = ['DEFERRED', 'INTEREST_ONLY', 'PAYMENT']

/** The longest schedule the backend computes. */
const MAX_INSTALLMENTS = 1200

/** A step as the form reads it: a figure left blank is undefined. */
export interface LoanStepDraft {
  kind: RepaymentKind
  installments?: number
  monthlyPayment?: number
}

interface LoanPlanDraft {
  steps: LoanStepDraft[]
  startDate?: string
  endDate?: string
  borrowedAmount?: number
  insuranceMonthly?: number
  insuranceMode?: string
}

interface LoanPlanIssue {
  path: (string | number)[]
  /** An i18n key. */
  message: string
}

const monthIndex = (iso: string) => Number(iso.slice(0, 4)) * 12 + Number(iso.slice(5, 7))

/** What keeps a repayment plan from making a schedule, each on the field to fix. */
export function loanPlanIssues({ steps, startDate, endDate, borrowedAmount, insuranceMonthly, insuranceMode }: LoanPlanDraft): LoanPlanIssue[] {
  if (steps.length === 0) return []
  const issues: LoanPlanIssue[] = []
  const included = insuranceMode === 'EXTERNAL' ? 0 : insuranceMonthly ?? 0
  steps.forEach((step, i) => {
    const count = step.installments
    if (count == null || !Number.isInteger(count) || count < 1 || count > MAX_INSTALLMENTS) {
      issues.push({ path: ['steps', i, 'installments'], message: 'debt.plan.installmentsInvalid' })
    }
    if (step.kind === 'PAYMENT' && !(step.monthlyPayment != null && step.monthlyPayment > 0 && step.monthlyPayment >= included)) {
      issues.push({ path: ['steps', i, 'monthlyPayment'], message: 'debt.plan.paymentInvalid' })
    }
  })
  // The terms are saved only with a borrowed amount: the plan would be dropped without a word.
  if (!borrowedAmount) issues.push({ path: ['borrowedAmount'], message: 'debt.plan.borrowedMissing' })
  if (!startDate) issues.push({ path: ['startDate'], message: 'debt.plan.startMissing' })
  const planned = steps.reduce((sum, step) => sum + (step.installments ?? 0), 0)
  if (startDate && endDate && monthIndex(endDate) - monthIndex(startDate) !== planned) {
    issues.push({ path: ['endDate'], message: 'debt.plan.lengthMismatch' })
  }
  return issues
}

/** The plan as saved: only a fixed payment keeps its amount. */
export function savedLoanSteps(steps: LoanStepDraft[] | undefined): LoanStep[] {
  return (steps ?? []).map(({ kind, installments, monthlyPayment }) => ({
    kind,
    installments: installments ?? 0,
    ...(kind === 'PAYMENT' ? { monthlyPayment } : {}),
  }))
}
