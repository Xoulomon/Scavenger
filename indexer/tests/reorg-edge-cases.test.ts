/**
 * Reorg edge-case tests — issue #1912
 *
 * Extends the basic reorg tests in `reorg-duplicate-events.test.ts` with
 * additional scenarios: empty stored hashes, all hashes matching, partial
 * overlap, and rollback across a range of ledgers.
 *
 * All DB access goes through a mock PoolClient — no database needed.
 */

import { detectAndHandleReorg, rollbackFromLedger, storeRawEvent } from '../src/sync/syncStatus'

jest.mock('../src/db/client', () => ({
  getPool: jest.fn(),
  withTransaction: jest.fn()
}))

function makeClient() {
  const queries: Array<{ text: string; values: unknown[] }> = []
  const client = {
    query: jest.fn().mockImplementation((text: string, values: unknown[]) => {
      queries.push({ text, values })
      return Promise.resolve({ rows: [] })
    }),
    _queries: queries
  }
  return client
}

function sqlTexts(client: ReturnType<typeof makeClient>): string[] {
  return client._queries.map((q) => q.text)
}

// ── detectAndHandleReorg edge cases ──────────────────────────────────────────

describe('detectAndHandleReorg — edge cases (issue #1912)', () => {
  it('no stored hashes → no reorg (nothing to compare)', async () => {
    const client = makeClient()
    // DB returns no rows: no events stored at this ledger yet
    client.query.mockResolvedValueOnce({ rows: [] })

    const result = await detectAndHandleReorg(client as any, 200, new Set(['0xnew']))

    expect(result).toBe(false)
    expect(sqlTexts(client).some((t) => t.includes('DELETE FROM raw_events'))).toBe(false)
  })

  it('all stored hashes present in incoming batch → no reorg', async () => {
    const client = makeClient()
    client.query.mockResolvedValueOnce({
      rows: [{ transaction_hash: '0xa' }, { transaction_hash: '0xb' }, { transaction_hash: '0xc' }]
    })

    const result = await detectAndHandleReorg(
      client as any,
      300,
      new Set(['0xa', '0xb', '0xc', '0xd']) // superset — all stored hashes present
    )

    expect(result).toBe(false)
  })

  it('partial overlap — one stored hash absent from incoming → reorg triggered', async () => {
    const client = makeClient()
    client.query.mockResolvedValueOnce({
      rows: [{ transaction_hash: '0xa' }, { transaction_hash: '0xstale' }]
    })

    const result = await detectAndHandleReorg(
      client as any,
      400,
      new Set(['0xa']) // '0xstale' is absent
    )

    expect(result).toBe(true)
    expect(sqlTexts(client).some((t) => t.includes('DELETE FROM raw_events'))).toBe(true)
  })

  it('single stored hash not in incoming set → reorg', async () => {
    const client = makeClient()
    client.query.mockResolvedValueOnce({ rows: [{ transaction_hash: '0xold' }] })

    const result = await detectAndHandleReorg(client as any, 500, new Set(['0xnew']))

    expect(result).toBe(true)
  })

  it('reorg at ledger N passes the correct ledger value to rollback', async () => {
    const client = makeClient()
    client.query.mockResolvedValueOnce({ rows: [{ transaction_hash: '0xmissing' }] })

    await detectAndHandleReorg(client as any, 777, new Set(['0xother']))

    // The DELETE and UPDATE queries issued by rollbackFromLedger must use ledger 777
    const ledgerValues = client._queries
      .filter(
        (q) => q.text.includes('DELETE FROM raw_events') || q.text.includes('UPDATE sync_status')
      )
      .flatMap((q) => q.values)

    expect(ledgerValues).toContain(777)
  })
})

// ── rollbackFromLedger edge cases ─────────────────────────────────────────────

describe('rollbackFromLedger — edge cases (issue #1912)', () => {
  it('passes the ledger sequence to every DELETE and UPDATE query', async () => {
    const client = makeClient()
    await rollbackFromLedger(client as any, 1000)

    for (const q of client._queries) {
      expect(q.values).toContain(1000)
    }
  })

  it('resets sync cursor to ledger - 1', async () => {
    const client = makeClient()
    await rollbackFromLedger(client as any, 50)

    const syncUpdate = client._queries.find((q) =>
      q.text.includes('UPDATE sync_status SET last_ledger')
    )
    expect(syncUpdate).toBeDefined()
    expect(syncUpdate?.values).toContain(49) // 50 - 1
  })

  it('issues at least one DELETE per indexed table', async () => {
    const client = makeClient()
    await rollbackFromLedger(client as any, 1)

    const texts = sqlTexts(client)
    const expectedTables = [
      'raw_events',
      'wastes',
      'participants',
      'waste_transfers',
      'token_rewards',
      'carbon_credits',
      'auctions'
    ]
    for (const table of expectedTables) {
      expect(texts.some((t) => t.includes(table))).toBe(true)
    }
  })

  it('rolling back ledger 1 sets sync cursor to 0', async () => {
    const client = makeClient()
    await rollbackFromLedger(client as any, 1)

    const syncUpdate = client._queries.find((q) =>
      q.text.includes('UPDATE sync_status SET last_ledger')
    )
    expect(syncUpdate?.values).toContain(0)
  })
})

// ── storeRawEvent re-entrancy under reorg scenario ───────────────────────────

describe('storeRawEvent after reorg (issue #1912)', () => {
  it('re-inserting the same event after a rollback uses ON CONFLICT DO NOTHING', async () => {
    const client = makeClient()

    const event = {
      ledgerSequence: 100,
      ledgerCloseTime: new Date('2024-01-01T00:00:00Z'),
      transactionHash: '0xreorg',
      contractId: 'C',
      eventType: 'recycled',
      topic: ['recycled', 'w1'],
      value: ['Plastic', '1']
    }

    // Simulate: store event, then reorg rolls back, then re-store same event
    await storeRawEvent(client as any, event)
    await rollbackFromLedger(client as any, 100)
    await storeRawEvent(client as any, event)

    const inserts = client._queries.filter((q) => q.text.includes('INSERT INTO raw_events'))
    expect(inserts).toHaveLength(2)
    expect(inserts[0].text).toMatch(/ON CONFLICT DO NOTHING/i)
    expect(inserts[1].text).toMatch(/ON CONFLICT DO NOTHING/i)
  })

  it('detectAndHandleReorg returns false when incoming batch is a strict superset', async () => {
    const client = makeClient()
    // Three stored hashes, all present in the (larger) incoming set
    client.query.mockResolvedValueOnce({
      rows: [{ transaction_hash: '0x1' }, { transaction_hash: '0x2' }, { transaction_hash: '0x3' }]
    })

    const result = await detectAndHandleReorg(
      client as any,
      600,
      new Set(['0x1', '0x2', '0x3', '0x4', '0x5'])
    )

    expect(result).toBe(false)
  })
})
