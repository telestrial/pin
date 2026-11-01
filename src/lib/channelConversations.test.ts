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
    const shown = withOwnComments(host, [
      comment('mine', '2026-11-01T11:00:00.000Z'),
    ])
    expect(shown?.comments.map((c) => c.sig)).toEqual(['mine', 'theirs'])
    expect(shown?.updatedAt).toBe(host.updatedAt)
  })

  it('shows a comment the host already carries once', () => {
    const published = comment('mine', '2026-11-01T09:00:00.000Z')
    const shown = withOwnComments(
      { ...host, comments: [published, ...host.comments] },
      [published],
    )
    expect(shown?.comments.map((c) => c.sig)).toEqual(['mine', 'theirs'])
  })

  it('shows your own comment where the host has published nothing', () => {
    const shown = withOwnComments(null, [
      comment('mine', '2026-11-01T11:00:00.000Z'),
    ])
    expect(shown?.comments.map((c) => c.sig)).toEqual(['mine'])
    expect(withOwnComments(null, [])).toBeNull()
  })
})
