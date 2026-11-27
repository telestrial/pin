import { describe, expect, it } from 'vitest'
import {
  type Conversation,
  type PublishedComment,
  withOwnComments,
} from './channelConversations'

function comment(sig: string, createdAt: string): PublishedComment {
  return {
    kind: 'comment',
    actor: 'did:dht:me',
    subject: 's',
    version: 'v',
    createdAt,
    sig,
    body: sig,
  }
}

describe('withOwnComments', () => {
  const host: Conversation = {
    comments: [comment('theirs', '2026-11-01T10:00:00.000Z')],
    updatedAt: '2026-11-01T10:05:00.000Z',
    withheld: [],
  }

  it('adds your own comments the host does not carry, newest first', () => {
    const shown = withOwnComments(
      host,
      [comment('mine', '2026-11-01T11:00:00.000Z')],
      null,
    )
    expect(shown?.comments.map((c) => c.sig)).toEqual(['mine', 'theirs'])
    expect(shown?.updatedAt).toBe(host.updatedAt)
  })

  it('shows a comment the host already carries once', () => {
    const published = comment('mine', '2026-11-01T09:00:00.000Z')
    const shown = withOwnComments(
      { ...host, comments: [published, ...host.comments] },
      [published],
      null,
    )
    expect(shown?.comments.map((c) => c.sig)).toEqual(['mine', 'theirs'])
  })

  it('shows your own comment where the host has published nothing', () => {
    const shown = withOwnComments(
      null,
      [comment('mine', '2026-11-01T11:00:00.000Z')],
      null,
    )
    expect(shown?.comments.map((c) => c.sig)).toEqual(['mine'])
    expect(withOwnComments(null, [], null)).toBeNull()
  })

  it('drops a comment of yours the host still carries and you no longer hold', () => {
    const withdrawn = comment('mine', '2026-11-01T09:00:00.000Z')
    const theirs = {
      ...comment('theirs', '2026-11-01T10:00:00.000Z'),
      actor: 'did:dht:them',
    }
    const carried = { ...host, comments: [withdrawn, theirs] }
    expect(
      withOwnComments(carried, [], 'did:dht:me')?.comments.map((c) => c.sig),
    ).toEqual(['theirs'])
    // Not knowing who you are, or not yet restored, keeps it.
    expect(
      withOwnComments(carried, [], null)?.comments.map((c) => c.sig),
    ).toEqual(['mine', 'theirs'])
  })
})
