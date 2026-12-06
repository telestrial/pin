// Inviting a person to one of this identity's members-only channels, by did:dht alone: the
// `invite` command, which seals the invitation to the encryption key their directory
// publishes. Somebody whose directory carries none cannot be invited until it does.

export { inviteMember as invitePerson, NoEncryptionKey } from './members'
