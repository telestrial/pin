// Asking to read a private channel, and answering such requests.
//
// Commands and reads on the Curator (`pin_curator::api`): the request is signed there and kept
// as this identity's own, where the deliver loop finds it and knocks it to the channel's
// author until it lands; withdrawing is a newer signed request, so it travels the same road
// and outranks the one it takes back. The Curator finds the channel's key in what it holds.

import { call, read } from './api'

/** A request to read a private channel, or its withdrawal, as its asker signed it. Mirrors
 *  `pin_channel::request::Request`. */
export type JoinRequest = {
  channelID: string
  author: string
  actor: string
  encKey: string
  createdAt: string
  withdrawn?: boolean
  sig: string
}

/** This identity's own request about one channel, and the `createdAt` of the request its
 *  author turned down, each null when there is none. */
export type MyRequestRecords = {
  request: JoinRequest | null
  denied: string | null
}

async function send(command: Parameters<typeof call>[0]): Promise<unknown> {
  const answer = await call(command)
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok
}

/** Ask to read a private channel, or withdraw the request (`withdrawn`). */
export async function requestAccess(
  channelID: string,
  author: string,
  withdrawn: boolean,
): Promise<JoinRequest> {
  return (await send({
    verb: withdrawn ? 'withdraw-request' : 'request-access',
    channelID,
    author,
  })) as JoinRequest
}

/** This identity's request about one channel and its denial, as the Curator holds them. */
export async function readMyRequest(
  channelID: string,
): Promise<MyRequestRecords> {
  const answer = await read({ read: 'my-request', channelID })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok as MyRequestRecords
}

/** Approve a standing request to read one of this identity's private channels: seats its
 *  asker, whose invitation then travels as any other does. */
export async function approveRequest(
  channelID: string,
  did: string,
): Promise<void> {
  await send({ verb: 'approve-request', channelID, did })
}

/** Deny a standing request to read one of this identity's private channels. */
export async function denyRequest(
  channelID: string,
  did: string,
): Promise<void> {
  await send({ verb: 'deny-request', channelID, did })
}

/** Who is waiting on an answer, per private channel this identity owns — standing, not
 *  already answered, not a member; people followed or watched first, the rest oldest
 *  first. The rule is the Curator's (`api::requests_view`). */
export async function readRequests(): Promise<Record<string, JoinRequest[]>> {
  const answer = await read({ read: 'requests' })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok as Record<string, JoinRequest[]>
}

/** Whether a request is standing: made, and not taken back. */
export function isStanding(request: JoinRequest | null): boolean {
  return !!request && !request.withdrawn
}
