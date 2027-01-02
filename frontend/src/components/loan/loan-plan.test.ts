import { describe, expect, it } from 'vitest'
import { loanPlanIssues, savedLoanSteps, type LoanStepDraft } from './loan-plan'

const steps: LoanStepDraft[] = [
  { kind: 'DEFERRED', installments: 3 },
  { kind: 'PAYMENT', installments: 9, monthlyPayment: 100 },
]
const plan = { steps, startDate: '2030-01-31', endDate: '2031-01-31', borrowedAmount: 900 }
const paths = (draft: Parameters<typeof loanPlanIssues>[0]) => loanPlanIssues(draft).map((issue) => issue.path.join('.'))

describe('loanPlanIssues', () => {
  it('accepts a plan as long as its dates, with or without an end date', () => {
    expect(paths(plan)).toEqual([])
    expect(paths({ ...plan, endDate: '' })).toEqual([])
  })

  it('asks nothing of a loan without a plan', () => {
    expect(paths({ steps: [] })).toEqual([])
  })

  it.each([
    ['another length than the dates', { endDate: '2031-02-28' }, ['endDate']],
    ['no start date', { startDate: '' }, ['startDate']],
    ['no borrowed amount', { borrowedAmount: undefined }, ['borrowedAmount']],
    ['a payment below the insurance it contains', { insuranceMonthly: 101 }, ['steps.1.monthlyPayment']],
    ['a payment below an insurance paid separately', { insuranceMonthly: 101, insuranceMode: 'EXTERNAL' }, []],
  ])('checks %s', (_case, change, expected) => {
    expect(paths({ ...plan, ...change })).toEqual(expected)
  })

  it.each([undefined, 0, 1.5, 1201])('refuses %s payments in a step', (installments) => {
    expect(paths({ ...plan, endDate: '', steps: [{ kind: 'DEFERRED', installments }] })).toEqual(['steps.0.installments'])
  })

  it.each([undefined, 0])('refuses a fixed payment of %s', (monthlyPayment) => {
    expect(paths({ ...plan, endDate: '', steps: [{ kind: 'PAYMENT', installments: 2, monthlyPayment }] })).toEqual(['steps.0.monthlyPayment'])
  })
})

describe('savedLoanSteps', () => {
  it('drops the amount left behind by a change of type', () => {
    expect(savedLoanSteps([{ kind: 'INTEREST_ONLY', installments: 2, monthlyPayment: 50 }, steps[1]])).toEqual([
      { kind: 'INTEREST_ONLY', installments: 2 },
      { kind: 'PAYMENT', installments: 9, monthlyPayment: 100 },
    ])
  })
})
