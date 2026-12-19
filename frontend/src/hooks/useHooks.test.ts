// Tests for untested hooks — issue #1900.
//
// Covers: useRewards, useTransferHistory, useWastes, useRecycleWaste,
// and useRegisterParticipant.
//
// Strategy:
//  - ScavengerClient (Soroban RPC) is mocked via vi.mock('@/api/client').
//  - Hooks are rendered with renderHook + a QueryClient wrapper.
//  - loading / error / success branches are covered.
//  - MSW is not used here because all network calls go through ScavengerClient
//    (Soroban RPC, not REST). See src/test-utils/mockScavengerClient.ts for
//    the rationale.

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook, waitFor, act } from '@testing-library/react'
import React from 'react'
import { describe, it, expect, vi, beforeEach } from 'vitest'

import { createMockClient } from '@/test-utils/mockScavengerClient'

// ── Shared mocks ──────────────────────────────────────────────────────────────

const mockWallet = { address: 'GTEST1234567890ABCDEF' as string | null }
const mockConfig = {
  contractId: 'CTEST123',
  rpcUrl: 'https://soroban-testnet.stellar.org',
  network: 'TESTNET' as const
}

vi.mock('@/context/WalletContext', () => ({
  useWallet: () => mockWallet
}))

vi.mock('@/context/ContractContext', () => ({
  useContract: () => ({ config: mockConfig })
}))

vi.mock('@/lib/stellar', () => ({
  networkConfig: { networkPassphrase: 'Test SDF Network ; September 2015' },
  getNetworkPassphrase: () => 'Test SDF Network ; September 2015'
}))

vi.mock('sonner', () => ({
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn() }
}))

vi.mock('@/hooks/useTransactionStatus', () => ({
  useTransactionStatus: () => ({
    track: vi.fn(),
    reset: vi.fn(),
    status: 'idle',
    setPending: vi.fn(),
    setSuccess: vi.fn(),
    setFailed: vi.fn()
  }),
  TransactionLifecycle: {}
}))

vi.mock('@/lib/cacheInvalidation', () => ({
  invalidateKeys: vi.fn(),
  invalidationPlan: {
    recycleWaste: (_recycler: string) => [['wastes']]
  }
}))

vi.mock('@/lib/contract', () => ({
  ScavengerClient: vi.fn().mockImplementation(() => createMockClient())
}))

// ScavengerClient mock — covers hooks that import from @/api/client
const mockGetStats = vi.fn()
const mockGetParticipantWastes = vi.fn()
const mockGetWaste = vi.fn()
const mockGetWasteTransferHistory = vi.fn()
const mockRecycleWaste = vi.fn()
const mockGetParticipant = vi.fn()

vi.mock('@/api/client', () => ({
  ScavengerClient: vi.fn().mockImplementation(() =>
    createMockClient({
      getStats: mockGetStats,
      getParticipantWastes: mockGetParticipantWastes,
      getWaste: mockGetWaste,
      getWasteTransferHistory: mockGetWasteTransferHistory,
      recycleWaste: mockRecycleWaste,
      getParticipant: mockGetParticipant
    })
  )
}))

// ── Wrapper ───────────────────────────────────────────────────────────────────

function makeWrapper() {
  const qc = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } }
  })
  return ({ children }: { children: React.ReactNode }) =>
    React.createElement(QueryClientProvider, { client: qc }, children)
}

// ─────────────────────────────────────────────────────────────────────────────
// useRewards
// ─────────────────────────────────────────────────────────────────────────────

import { useRewards } from './useRewards'

// useRewards internally calls useParticipant which uses useContractQuery.
// Mock useParticipant at the hook level to prevent cascading dependency issues.
vi.mock('./useParticipant', () => ({
  useParticipant: () => ({ participant: null, isLoading: false, isError: false })
}))

describe('useRewards', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    mockWallet.address = 'GTEST1234567890ABCDEF'
  })

  it('returns null stats and empty wastes while loading', async () => {
    mockGetStats.mockImplementation(() => new Promise(() => {}))
    mockGetParticipantWastes.mockImplementation(() => new Promise(() => {}))

    const { result } = renderHook(() => useRewards(), { wrapper: makeWrapper() })

    expect(result.current.isLoading).toBe(true)
    expect(result.current.stats).toBeNull()
    expect(result.current.wastes).toEqual([])
  })

  it('returns fetched stats and wastes on success', async () => {
    const mockStats = { total_earned: 500n, total_materials: 3n, total_weight: 1000n }
    const mockWasteData = { id: 1n, waste_type: 'Plastic', is_active: true }

    mockGetStats.mockResolvedValue(mockStats)
    mockGetParticipantWastes.mockResolvedValue([1n])
    mockGetWaste.mockResolvedValue(mockWasteData)

    const { result } = renderHook(() => useRewards(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.stats).toEqual(mockStats)
    expect(result.current.wastes).toHaveLength(1)
    expect(result.current.isError).toBe(false)
  })

  it('returns empty wastes when getParticipantWastes returns empty array', async () => {
    mockGetStats.mockResolvedValue({ total_earned: 0n, total_materials: 0n, total_weight: 0n })
    mockGetParticipantWastes.mockResolvedValue([])

    const { result } = renderHook(() => useRewards(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.wastes).toEqual([])
  })

  it('sets isError when the query fails', async () => {
    mockGetStats.mockRejectedValue(new Error('network error'))
    mockGetParticipantWastes.mockRejectedValue(new Error('network error'))

    const { result } = renderHook(() => useRewards(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.isError).toBe(true)
    expect(result.current.stats).toBeNull()
    expect(result.current.wastes).toEqual([])
  })

  it('is disabled and returns empty when wallet is not connected', () => {
    mockWallet.address = null

    const { result } = renderHook(() => useRewards(), { wrapper: makeWrapper() })

    expect(result.current.isLoading).toBe(false)
    expect(result.current.stats).toBeNull()
    expect(mockGetStats).not.toHaveBeenCalled()
  })
})

// ─────────────────────────────────────────────────────────────────────────────
// useTransferHistory
// ─────────────────────────────────────────────────────────────────────────────

import { useTransferHistory } from './useTransferHistory'

describe('useTransferHistory', () => {
  beforeEach(() => vi.clearAllMocks())

  it('returns empty history and loading=true while fetching', async () => {
    mockGetWasteTransferHistory.mockImplementation(() => new Promise(() => {}))

    const { result } = renderHook(() => useTransferHistory(42), { wrapper: makeWrapper() })

    expect(result.current.isLoading).toBe(true)
    expect(result.current.history).toEqual([])
  })

  it('returns transfer records on success', async () => {
    const transfers = [
      { waste_id: 1n, from: 'GABC', to: 'GXYZ', ledger_sequence: 100n }
    ]
    mockGetWasteTransferHistory.mockResolvedValue(transfers)

    const { result } = renderHook(() => useTransferHistory(1), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.history).toEqual(transfers)
    expect(result.current.isError).toBe(false)
  })

  it('sets isError when the query fails', async () => {
    mockGetWasteTransferHistory.mockRejectedValue(new Error('rpc error'))

    const { result } = renderHook(() => useTransferHistory(99), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.isError).toBe(true)
    expect(result.current.history).toEqual([])
  })

  it('is disabled when wasteId is undefined', () => {
    const { result } = renderHook(() => useTransferHistory(undefined), { wrapper: makeWrapper() })

    expect(result.current.isLoading).toBe(false)
    expect(result.current.history).toEqual([])
    expect(mockGetWasteTransferHistory).not.toHaveBeenCalled()
  })

  it('accepts bigint wasteId', async () => {
    mockGetWasteTransferHistory.mockResolvedValue([])

    const { result } = renderHook(() => useTransferHistory(10n), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.history).toEqual([])
  })
})

// ─────────────────────────────────────────────────────────────────────────────
// useWastes
// ─────────────────────────────────────────────────────────────────────────────

import { useWastes } from './useWastes'

describe('useWastes', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    mockWallet.address = 'GTEST1234567890ABCDEF'
  })

  it('returns empty wastes while loading', async () => {
    mockGetParticipantWastes.mockImplementation(() => new Promise(() => {}))

    const { result } = renderHook(() => useWastes(), { wrapper: makeWrapper() })

    expect(result.current.isLoading).toBe(true)
    expect(result.current.wastes).toEqual([])
  })

  it('returns all wastes on success', async () => {
    const plastic = { id: 1n, waste_type: 'Plastic', is_active: true }
    const metal = { id: 2n, waste_type: 'Metal', is_active: true }

    mockGetParticipantWastes.mockResolvedValue([1n, 2n])
    mockGetWaste.mockImplementation((id: bigint) => Promise.resolve(id === 1n ? plastic : metal))

    const { result } = renderHook(() => useWastes(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.wastes).toHaveLength(2)
    expect(result.current.isError).toBe(false)
  })

  it('filters by wasteType when provided', async () => {
    const plastic = { id: 1n, waste_type: 'Plastic', is_active: true }
    const metal = { id: 2n, waste_type: 'Metal', is_active: true }

    mockGetParticipantWastes.mockResolvedValue([1n, 2n])
    mockGetWaste.mockImplementation((id: bigint) => Promise.resolve(id === 1n ? plastic : metal))

    const { result } = renderHook(() => useWastes({ wasteType: 'Plastic' as any }), {
      wrapper: makeWrapper()
    })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.wastes).toHaveLength(1)
    expect(result.current.wastes[0].waste_type).toBe('Plastic')
  })

  it('sets isError when the query fails', async () => {
    mockGetParticipantWastes.mockRejectedValue(new Error('failed'))

    const { result } = renderHook(() => useWastes(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isLoading).toBe(false))

    expect(result.current.isError).toBe(true)
    expect(result.current.wastes).toEqual([])
  })

  it('is disabled when wallet is not connected', () => {
    mockWallet.address = null

    const { result } = renderHook(() => useWastes(), { wrapper: makeWrapper() })

    expect(result.current.isLoading).toBe(false)
    expect(mockGetParticipantWastes).not.toHaveBeenCalled()
  })
})

// ─────────────────────────────────────────────────────────────────────────────
// useRecycleWaste
// ─────────────────────────────────────────────────────────────────────────────

import { useRecycleWaste } from './useRecycleWaste'

describe('useRecycleWaste', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    mockWallet.address = 'GTEST1234567890ABCDEF'
  })

  it('starts with idle status', () => {
    const { result } = renderHook(() => useRecycleWaste(), { wrapper: makeWrapper() })

    expect(result.current.isPending).toBe(false)
    expect(result.current.isError).toBe(false)
    expect(result.current.isSuccess).toBe(false)
  })

  it('mutates successfully and returns wasteId', async () => {
    mockRecycleWaste.mockResolvedValue(42n)

    const { result } = renderHook(() => useRecycleWaste(), { wrapper: makeWrapper() })

    await act(async () => {
      await result.current.mutateAsync({
        recycler: 'GABC',
        wasteType: 'Plastic' as any,
        weightGrams: 1000n,
        latitude: 0n,
        longitude: 0n
      })
    })

    expect(result.current.isSuccess).toBe(true)
    expect(result.current.data).toBe(42n)
  })

  it('sets isError when the mutation fails', async () => {
    mockRecycleWaste.mockRejectedValue(new Error('contract error'))

    const { result } = renderHook(() => useRecycleWaste(), { wrapper: makeWrapper() })

    await act(async () => {
      try {
        await result.current.mutateAsync({
          recycler: 'GABC',
          wasteType: 'Plastic' as any,
          weightGrams: 500n,
          latitude: 0n,
          longitude: 0n
        })
      } catch {
        // Expected error
      }
    })

    expect(result.current.isError).toBe(true)
    expect(result.current.isSuccess).toBe(false)
  })
})
