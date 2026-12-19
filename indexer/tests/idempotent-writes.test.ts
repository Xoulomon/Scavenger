/**
 * Idempotent write tests — issue #1912
 *
 * Verifies that the store stage uses `ON CONFLICT DO NOTHING` (or the
 * equivalent conflict-safe clause) for every INSERT that must be idempotent,
 * so replaying the same event a second time never raises a constraint error
 * and never double-counts rows.
 *
 * All DB access is replaced by a lightweight mock PoolClient — no database needed.
 */

import { storeEvent } from '../src/pipeline/store'
import { storeRawEvent } from '../src/sync/syncStatus'
import { TransformedEvent } from '../src/pipeline/types'

jest.mock('../src/db/client', () => ({
  getPool: jest.fn(),
  withTransaction: jest.fn()
}))

// ── mock client helper ────────────────────────────────────────────────────────

function makeMockClient() {
  const queries: Array<{ text: string; values: unknown[] }> = []
  return {
    query: jest.fn().mockImplementation((text: string, values: unknown[]) => {
      queries.push({ text, values })
      return Promise.resolve({ rows: [], rowCount: 0 })
    }),
    _queries: queries
  }
}

const META = {
  ledgerSequence: 500,
  ledgerCloseTime: new Date('2024-03-01T00:00:00Z'),
  transactionHash: '0xidempotent',
  contractId: 'C_IDEM'
}

// ── storeRawEvent ─────────────────────────────────────────────────────────────

describe('storeRawEvent — idempotent INSERT (issue #1912)', () => {
  it('uses ON CONFLICT DO NOTHING so duplicate raw events are silently ignored', async () => {
    const client = makeMockClient()

    const rawEvent = {
      ...META,
      eventType: 'recycled',
      topic: ['recycled', 'w1'],
      value: ['Plastic', '10']
    }

    await storeRawEvent(client as any, rawEvent)

    const q = client._queries[0]
    expect(q).toBeDefined()
    expect(q.text).toMatch(/INSERT INTO raw_events/i)
    expect(q.text).toMatch(/ON CONFLICT DO NOTHING/i)
  })

  it('stores the correct field values in the INSERT', async () => {
    const client = makeMockClient()

    await storeRawEvent(client as any, {
      ledgerSequence: 123,
      ledgerCloseTime: new Date('2024-01-01T00:00:00Z'),
      transactionHash: '0xabc',
      contractId: 'CTEST',
      eventType: 'transferred',
      topic: ['transferred', 'w2'],
      value: ['alice', 'bob']
    })

    const q = client._queries[0]
    expect(q.values).toContain(123)
    expect(q.values).toContain('0xabc')
    expect(q.values).toContain('CTEST')
    expect(q.values).toContain('transferred')
  })

  it('calling storeRawEvent twice with the same event does not throw', async () => {
    const client = makeMockClient()
    const rawEvent = {
      ...META,
      eventType: 'recycled',
      topic: ['recycled', 'w1'],
      value: ['Plastic', '10']
    }

    await storeRawEvent(client as any, rawEvent)
    await storeRawEvent(client as any, rawEvent)

    // Both calls should fire one query each — no throw
    expect(client.query).toHaveBeenCalledTimes(2)
    expect(client._queries[0].text).toMatch(/ON CONFLICT DO NOTHING/i)
    expect(client._queries[1].text).toMatch(/ON CONFLICT DO NOTHING/i)
  })
})

// ── storeEvent — WasteRegistered ──────────────────────────────────────────────

describe('storeEvent WasteRegistered — idempotent INSERT (issue #1912)', () => {
  it('uses ON CONFLICT DO NOTHING', async () => {
    const client = makeMockClient()
    const event: TransformedEvent = {
      ...META,
      kind: 'WasteRegistered',
      wasteId: 'W-IDEM-1',
      wasteType: 'Plastic' as any,
      weight: '50',
      recycler: 'GRECY...',
      lat: '0',
      lon: '0'
    }

    await storeEvent(client as any, event)

    const q = client._queries[0]
    expect(q.text).toMatch(/INSERT INTO wastes/i)
    expect(q.text).toMatch(/ON CONFLICT.*DO NOTHING/i)
  })

  it('replaying WasteRegistered does not error', async () => {
    const client = makeMockClient()
    const event: TransformedEvent = {
      ...META,
      kind: 'WasteRegistered',
      wasteId: 'W-REPLAY',
      wasteType: 'Metal' as any,
      weight: '10',
      recycler: 'GRECY...',
      lat: '1',
      lon: '2'
    }

    await storeEvent(client as any, event)
    await storeEvent(client as any, event)

    expect(client.query).toHaveBeenCalledTimes(2)
  })
})

// ── storeEvent — AuctionCreated ───────────────────────────────────────────────

describe('storeEvent AuctionCreated — idempotent INSERT (issue #1912)', () => {
  it('uses ON CONFLICT DO NOTHING', async () => {
    const client = makeMockClient()
    const event: TransformedEvent = {
      ...META,
      kind: 'AuctionCreated',
      auctionId: 'AUC-IDEM',
      wasteId: 'W-AUC',
      creator: 'GCREATE...',
      startPrice: '200',
      endTime: '99999'
    }

    await storeEvent(client as any, event)

    const q = client._queries[0]
    expect(q.text).toMatch(/INSERT INTO auctions/i)
    expect(q.text).toMatch(/ON CONFLICT.*DO NOTHING/i)
  })
})

// ── storeEvent — ParticipantRegistered ───────────────────────────────────────

describe('storeEvent ParticipantRegistered — upsert on conflict (issue #1912)', () => {
  it('uses ON CONFLICT ... DO UPDATE so re-registration updates name and role', async () => {
    const client = makeMockClient()
    const event: TransformedEvent = {
      ...META,
      kind: 'ParticipantRegistered',
      address: 'GPART...',
      role: 'Collector' as any,
      name: 'Alice',
      lat: '0',
      lon: '0'
    }

    await storeEvent(client as any, event)

    const q = client._queries[0]
    expect(q.text).toMatch(/INSERT INTO participants/i)
    // Participant re-registration uses DO UPDATE (not DO NOTHING) to keep data current
    expect(q.text).toMatch(/ON CONFLICT.*DO UPDATE/i)
  })
})
