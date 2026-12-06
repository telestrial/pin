import { useEffect } from 'react'
import type { PostPlace } from '../core/channels'
import type { FeedChannel, FeedEntry } from '../core/feed'
import { postKey } from '../core/feedView'
import type { ItemRef } from '../core/types'
import { command } from '../lib/api'
import { isWithheld, type ThreadEntry } from '../lib/channelConversations'
import type { EndorsedItem } from '../lib/engagement'
import { useChannelVisit } from '../lib/hooks/useChannelVisit'
import { useDeletingPosts } from '../lib/hooks/usePending'
import { opened } from '../lib/openedView'
import { postTarget } from '../lib/pins'
import { useAuthStore } from '../stores/auth'
import { useCuratorStore } from '../stores/curator'
import { manifestsOnScreen, useFeedStore } from '../stores/feed'
import { useReadChannels } from '../stores/reading'
import { useToastStore } from '../stores/toast'
import { ActivityView } from './ActivityView'
import { CommentPage } from './CommentPage'
import { Compose } from './Compose'
import { CurateView } from './CurateView'
import { ChannelsView } from './channel/ChannelsView'
import { ChannelView } from './channel/ChannelView'
import { CreateChannel } from './channel/CreateChannel'
import { EditChannel } from './channel/EditChannel'
import { EditProfile } from './EditProfile'
import { HandleDirectory } from './HandleDirectory'
import { HomeFeed } from './HomeFeed'
import { MyStorage } from './MyStorage'
import { OpeningLink } from './OpeningLink'
import { OpenPinLink } from './OpenPinLink'
import { OutdatedAccount } from './OutdatedAccount'
import { PinSidebar } from './pin/PinSidebar'
import { ReadApp } from './read/ReadApp'
import { ReadAudio } from './read/ReadAudio'
import { ReadFile } from './read/ReadFile'
import { ReadImage } from './read/ReadImage'
import { ReadText } from './read/ReadText'
import { ReadVideo } from './read/ReadVideo'
import { SettingsView } from './SettingsView'
import { Sidebar } from './Sidebar'
import { FormCard } from './ui/FormCard'

export type View =
  | { kind: 'idle' }
  // returnTo: where you were when you pressed +, which is where a submit or a cancel
  // puts you back. The new channel appears in the sidebar as it is set up.
  | { kind: 'creating'; returnTo: View }
  | { kind: 'subscribing' }
  // A pasted link to a post or a comment, while its channel is read.
  | {
      kind: 'opening-link'
      link: {
        didDht: string
        channelID: string
        channelKey: string
        place: PostPlace
      }
    }
  | { kind: 'channels' }
  | {
      kind: 'viewing-channel'
      authorHandle: string
      channelID: string
      // K, when this page was reached by BROWSING rather than from something already
      // held — a search hit, or a card on somebody's profile. Absent for a channel you
      // watch or own, whose key is in your own settings.
      //
      // Carried on the navigation because that is where it is known: the corpus row and
      // the directory entry both hold it, and dropping it at the boundary is what left a
      // browsed channel rendering an empty page.
      channelKey?: string
      // Whose channel it is, when browsing: the did:dht its manifest must be signed by.
      // Its own field rather than `authorHandle`, which the page matches feed entries on
      // and which a did:dht channel leaves empty.
      authorDid?: string
    }
  | {
      kind: 'editing-channel'
      channelID: string
      channelKey: string
      returnTo: View
    }
  | {
      kind: 'editing-post'
      item: ItemRef
      channelID: string
      returnTo: View
    }
  | { kind: 'settings' }
  | { kind: 'curate' }
  | { kind: 'activity' }
  | { kind: 'reading'; entry: FeedEntry; returnTo: View }
  // One comment and its replies. Its own view rather than a mode of `reading`, because
  // what it opens is not an item: a comment has no ItemRef, no channel of its own, and a
  // subject derived from who wrote it rather than from where it sits.
  | {
      kind: 'reading-comment'
      comment: ThreadEntry
      post: { channelID: string; publishedAt: string }
      /** What the comment was said on, when known — the post, or the comment it replies to.
       *  A comment opened from a feed row arrives without it. */
      on?: EndorsedItem
      channel: FeedChannel
      returnTo: View
    }
  | { kind: 'storage'; returnTo: View }
  // returnTo is OPTIONAL — sidebar's My Profile sets it undefined (primary
  // nav, no Back), @handle clicks set it to the calling view (contextual
  // nav, Back returns to that view).
  | { kind: 'handle-directory'; handle: string; returnTo?: View }
  | { kind: 'editing-profile'; returnTo: View }

/** The view state lives in `App` rather than here, so the navbar's search box can
 *  navigate: it is rendered a level above this and a pick has to land somewhere. Nothing
 *  else about it changed — `setView` is the same call at the same sixty-odd sites. */
export function Home({
  view,
  setView,
}: {
  view: View
  setView: (view: View) => void
}) {
  const subscriptions = useAuthStore((s) => s.subscriptions)
  const reading = useReadChannels()
  const myChannels = useAuthStore((s) => s.myChannels)
  const myDidDht = useAuthStore((s) => s.myDidDht)
  const settingsLoaded = useAuthStore((s) => s.settingsLoaded)
  const docRestore = useCuratorStore((s) => s.docRestore)
  const addToast = useToastStore((s) => s.addToast)
  // A post's ⋯ opens the editor for it, and saving or cancelling comes back to the list it
  // was opened from.
  const editPost = (entry: FeedEntry, returnTo: View) =>
    setView({
      kind: 'editing-post',
      item: entry.item,
      channelID: entry.channel.channelID,
      returnTo,
    })
  // A post or comment page is a view of its channel; one this identity does not read is
  // visited, which records it.
  const pageChannel =
    view.kind === 'reading'
      ? view.entry.channel
      : view.kind === 'reading-comment'
        ? view.channel
        : undefined
  useChannelVisit(pageChannel?.channelID, pageChannel?.authorDidDht)
  // A post's page shows the post as its channel's record has it NOW, found by its moment,
  // which an edit keeps — so an edit landing while the page is open shows on it. The copy
  // the page was opened with stands in while no record of the channel is held.
  const pageManifest = useFeedStore((s) =>
    view.kind === 'reading'
      ? manifestsOnScreen(s)[view.entry.channel.channelID]
      : undefined,
  )
  const pageItem =
    view.kind === 'reading'
      ? (pageManifest?.items.find(
          (i) => i.publishedAt === view.entry.item.publishedAt,
        ) ?? view.entry.item)
      : undefined
  // A post being deleted leaves every feed at once; its own page leaves with it, back to
  // where you came from — whichever device of yours accepted the delete.
  const deleting = useDeletingPosts()
  const deletingThisPage =
    view.kind === 'reading' &&
    deleting.has(
      postKey(view.entry.channel.channelID, view.entry.item.publishedAt),
    )
  useEffect(() => {
    if (deletingThisPage && view.kind === 'reading') setView(view.returnTo)
  }, [deletingThisPage, view, setView])

  function gotoCreating() {
    // Creating/publishing writes only to iroh/Sia now — no Bluesky session gate.
    // Pressing + on the form itself keeps the original way back.
    setView({
      kind: 'creating',
      returnTo: view.kind === 'creating' ? view.returnTo : view,
    })
  }

  function renderSidebar(activeChannelID?: string, activeHome = false) {
    // The directory page for your own did:dht is what My Profile points
    // at — same view as clicking your identity anywhere else in the app,
    // resolved off atproto via your identity-doc. returnTo is captured from
    // the live `view` closure so Back retraces to wherever the user opened
    // the sidebar from.
    const activeProfile =
      view.kind === 'handle-directory' && view.handle === myDidDht
    return (
      <Sidebar
        onHome={() => setView({ kind: 'idle' })}
        onProfile={
          myDidDht
            ? () =>
                // Primary nav: no returnTo → no Back on the profile.
                // The sidebar IS the way back.
                setView({
                  kind: 'handle-directory',
                  handle: myDidDht,
                })
            : undefined
        }
        onActivity={() => setView({ kind: 'activity' })}
        onCurate={() => setView({ kind: 'curate' })}
        onSettings={() => setView({ kind: 'settings' })}
        onCreate={gotoCreating}
        onOpenLink={() => setView({ kind: 'subscribing' })}
        onSeeAll={() => setView({ kind: 'channels' })}
        onChannelClick={(authorHandle, channelID) =>
          setView({
            kind: 'viewing-channel',
            authorHandle,
            channelID,
          })
        }
        activeHome={activeHome}
        activeProfile={activeProfile}
        activeActivity={view.kind === 'activity'}
        activeCurate={view.kind === 'curate'}
        activeSettings={view.kind === 'settings'}
        activeChannelID={activeChannelID}
      />
    )
  }

  function renderPinSidebar() {
    return (
      <PinSidebar
        onItemClick={(ref) =>
          setView({
            kind: 'reading',
            entry: { item: ref.item, channel: ref.channel },
            returnTo: { kind: 'idle' },
          })
        }
        onStorageClick={() => setView({ kind: 'storage', returnTo: view })}
      />
    )
  }

  if (view.kind === 'storage') {
    const returnTo = view.returnTo
    const storageView = view
    return (
      <MyStorage
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
        onClose={() => setView(returnTo)}
        onItemClick={(ref) =>
          setView({
            kind: 'reading',
            entry: { item: ref.item, channel: ref.channel },
            returnTo: storageView,
          })
        }
        onChannelClick={(authorHandle, channelID) =>
          setView({ kind: 'viewing-channel', authorHandle, channelID })
        }
        onHandleClick={(handle) =>
          setView({ kind: 'handle-directory', handle, returnTo: storageView })
        }
      />
    )
  }

  if (view.kind === 'reading-comment') {
    const commentView = view
    return (
      <CommentPage
        comment={view.comment}
        post={view.post}
        on={view.on}
        channel={view.channel}
        onBack={() => setView(commentView.returnTo)}
        backLabel="Back"
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
        onHandleClick={(handle) =>
          setView({
            kind: 'handle-directory',
            handle,
            returnTo: commentView,
          })
        }
        // A reply's own page, one level further down. Flat all the way: each level shows
        // the replies to the thing at its head, and its counts and its list agree.
        onOpenComment={(comment) =>
          setView({
            kind: 'reading-comment',
            comment,
            post: commentView.post,
            // A reply is said on the comment this page shows.
            on: isWithheld(commentView.comment)
              ? undefined
              : {
                  ...commentView.post,
                  comment: {
                    actor: commentView.comment.actor,
                    createdAt: commentView.comment.createdAt,
                  },
                },
            channel: commentView.channel,
            returnTo: commentView,
          })
        }
      />
    )
  }

  if (view.kind === 'handle-directory') {
    const returnTo = view.returnTo
    const directoryView = view
    return (
      <HandleDirectory
        handle={view.handle}
        onBack={returnTo ? () => setView(returnTo) : undefined}
        onItemClick={(entry) => setView(opened(entry, directoryView))}
        onEditPost={(entry) => editPost(entry, directoryView)}
        onChannelClick={(authorHandle, channelID, channelKey) =>
          setView({
            kind: 'viewing-channel',
            authorHandle,
            channelID,
            channelKey,
            authorDid: directoryView.handle,
          })
        }
        onHandleClick={(handle) =>
          setView({
            kind: 'handle-directory',
            handle,
            returnTo: directoryView,
          })
        }
        onEditProfile={() =>
          // Profile edits write only to the local store + identity-doc (Sia +
          // pkarr) — no Bluesky session gate.
          setView({ kind: 'editing-profile', returnTo: directoryView })
        }
        onCreate={gotoCreating}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      />
    )
  }

  if (view.kind === 'editing-profile') {
    const returnTo = view.returnTo
    return (
      <EditProfile
        onCancel={() => setView(returnTo)}
        onSaved={() => {
          addToast('Profile saved')
          setView(returnTo)
        }}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      />
    )
  }

  if (view.kind === 'creating') {
    const returnTo = view.returnTo
    return (
      <CreateChannel
        onCancel={() => setView(returnTo)}
        onCreated={() => setView(returnTo)}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      />
    )
  }

  if (view.kind === 'settings') {
    return (
      <FormCard
        onBack={() => setView({ kind: 'idle' })}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      >
        <SettingsView />
      </FormCard>
    )
  }

  if (view.kind === 'activity') {
    const activityView = view
    return (
      <FormCard
        onBack={() => setView({ kind: 'idle' })}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      >
        <ActivityView
          onOpenEntry={(entry) => setView(opened(entry, activityView))}
          onHandleClick={(handle) =>
            setView({
              kind: 'handle-directory',
              handle,
              returnTo: activityView,
            })
          }
        />
      </FormCard>
    )
  }

  if (view.kind === 'curate') {
    return (
      <FormCard
        onBack={() => setView({ kind: 'idle' })}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      >
        <CurateView
          onHandleClick={(handle) =>
            setView({ kind: 'handle-directory', handle, returnTo: view })
          }
        />
      </FormCard>
    )
  }

  if (view.kind === 'subscribing') {
    return (
      <OpenPinLink
        onCancel={() => setView({ kind: 'idle' })}
        onOpenChannel={(authorHandle, didDht, channelID, channelKey) =>
          setView({
            kind: 'viewing-channel',
            // A did:dht link carries no handle, and the page resolves the author's name
            // off the manifest it reads — so the handle is only ever the legacy form.
            authorHandle: didDht ? '' : authorHandle,
            channelID,
            channelKey,
            authorDid: didDht,
          })
        }
        onOpenProfile={(didDht) =>
          setView({ kind: 'handle-directory', handle: didDht })
        }
        onOpenPost={(link) => setView({ kind: 'opening-link', link })}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      />
    )
  }

  if (view.kind === 'opening-link') {
    const { link } = view
    return (
      <OpeningLink
        link={link}
        onBack={() => setView({ kind: 'subscribing' })}
        onOpen={(target) => {
          const channelPage: View = {
            kind: 'viewing-channel',
            authorHandle: '',
            channelID: link.channelID,
            channelKey: link.channelKey,
            authorDid: link.didDht,
          }
          if (target.kind === 'channel') {
            if (target.missing) addToast('That post isn’t here anymore')
            return setView(channelPage)
          }
          const reading: View = {
            kind: 'reading',
            entry: { item: target.item, channel: target.channel },
            returnTo: channelPage,
          }
          if (target.kind === 'post') {
            if (target.missing) addToast('That comment isn’t here anymore')
            return setView(reading)
          }
          setView({
            kind: 'reading-comment',
            comment: target.comment,
            post: {
              channelID: link.channelID,
              publishedAt: target.item.publishedAt,
            },
            channel: target.channel,
            returnTo: reading,
          })
        }}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      />
    )
  }

  if (view.kind === 'channels') {
    return (
      <ChannelsView
        onCancel={() => setView({ kind: 'idle' })}
        onChannelClick={(authorHandle, channelID) =>
          setView({
            kind: 'viewing-channel',
            authorHandle,
            channelID,
          })
        }
        onHandleClick={(handle) =>
          setView({
            kind: 'handle-directory',
            handle,
            returnTo: { kind: 'channels' },
          })
        }
        onUnsubscribe={async (channelID, name) => {
          if (
            !window.confirm(
              `Unsubscribe from "${name}"? Items already pinned to your storage stay where they are.`,
            )
          )
            return
          // The feed follows the read set, which may still hold this channel.
          await command({ verb: 'unwatch', channelID })
          addToast(`Stopped watching "${name}"`)
        }}
        sidebar={renderSidebar()}
        rightSidebar={renderPinSidebar()}
      />
    )
  }

  if (view.kind === 'viewing-channel') {
    const channelView = view
    const owned = myChannels.find((c) => c.channelID === view.channelID)
    const channelComposerSlot = owned ? (
      <Compose channels={[owned]} />
    ) : undefined
    const handleUnpinChannel = async () => {
      if (!owned) return
      const confirmation = window.prompt(
        `Delete “${owned.name}”?

This deletes the channel and everything in it from your storage. Followers will no longer see it, and reposts of its posts stop showing.

Anyone who pinned a post keeps their own copy.

Type DELETE to confirm.`,
      )
      if (confirmation !== 'DELETE') return
      try {
        // Off every screen and out of the directory as soon as it is accepted; the Curator
        // marks it deleted and frees its bytes in the background (`delete-channel`).
        await command({ verb: 'delete-channel', channelID: owned.channelID })
        useFeedStore.getState().removeChannel(owned.channelID)
        addToast(`Deleted “${owned.name}”`)
        setView({ kind: 'idle' })
      } catch (err) {
        addToast(
          err instanceof Error ? err.message : 'Failed to delete channel',
        )
      }
    }
    return (
      <ChannelView
        authorHandle={view.authorHandle}
        channelID={view.channelID}
        channelKey={view.channelKey}
        authorDid={view.authorDid}
        onItemClick={(entry) => setView(opened(entry, channelView))}
        onEditPost={(entry) => editPost(entry, channelView)}
        onChannelClick={(authorHandle, channelID) =>
          setView({
            kind: 'viewing-channel',
            authorHandle,
            channelID,
          })
        }
        onHandleClick={(handle) =>
          setView({
            kind: 'handle-directory',
            handle,
            returnTo: channelView,
          })
        }
        onEdit={
          owned
            ? () =>
                setView({
                  kind: 'editing-channel',
                  channelID: owned.channelID,
                  channelKey: owned.channelKey,
                  returnTo: channelView,
                })
            : undefined
        }
        onUnpin={owned ? handleUnpinChannel : undefined}
        onBack={() => setView({ kind: 'idle' })}
        composerSlot={channelComposerSlot}
        sidebar={renderSidebar(view.channelID)}
        rightSidebar={
          <PinSidebar
            onItemClick={(ref) =>
              setView({
                kind: 'reading',
                entry: { item: ref.item, channel: ref.channel },
                returnTo: channelView,
              })
            }
            onStorageClick={() =>
              setView({ kind: 'storage', returnTo: channelView })
            }
          />
        }
      />
    )
  }

  if (view.kind === 'editing-channel') {
    const returnTo = view.returnTo
    return (
      <EditChannel
        channelID={view.channelID}
        channelKey={view.channelKey}
        onCancel={() => setView(returnTo)}
        onSaved={() => setView(returnTo)}
        sidebar={renderSidebar(view.channelID)}
        rightSidebar={renderPinSidebar()}
      />
    )
  }

  if (view.kind === 'editing-post') {
    const returnTo = view.returnTo
    const owned = myChannels.find((c) => c.channelID === view.channelID)
    if (!owned) {
      // Channel no longer owned (unpinned mid-flow) — bail back.
      setView(returnTo)
      return null
    }
    return (
      <div className="flex-1 p-6 lg:min-h-0">
        <div className="flex flex-col gap-6 lg:h-full lg:min-h-0 lg:flex-row lg:items-start">
          {renderSidebar(view.channelID)}
          <div className="flex-1 min-w-0 lg:max-h-full lg:overflow-y-auto">
            <Compose
              channels={[owned]}
              editing={{
                item: view.item,
                channelID: view.channelID,
                onCancel: () => setView(returnTo),
              }}
            />
          </div>
          {renderPinSidebar()}
        </div>
      </div>
    )
  }

  if (view.kind === 'reading') {
    const { channel } = view.entry
    const item = pageItem ?? view.entry.item
    const returnTo = view.returnTo
    const onBack = () => setView(returnTo)
    const sidebar = renderSidebar(channel.channelID)
    const readingView = view
    // Reading view's right sidebar passes returnTo through unchanged on
    // pinned-item navigation, so clicking a pinned item replaces the current
    // reading view rather than pushing onto the back stack.
    const rightSidebar = (
      <PinSidebar
        onItemClick={(ref) =>
          setView({
            kind: 'reading',
            entry: { item: ref.item, channel: ref.channel },
            returnTo: view.returnTo,
          })
        }
        onStorageClick={() =>
          setView({ kind: 'storage', returnTo: readingView })
        }
      />
    )
    const backLabel =
      view.returnTo.kind === 'viewing-channel'
        ? `Back to ${channel.name}`
        : view.returnTo.kind === 'storage'
          ? 'Back to My Storage'
          : 'Back to feed'
    const ownedForEdit = myChannels.find(
      (c) => c.channelID === channel.channelID,
    )
    // Edit is owner-only and post-only (channels are post-only; non-text
    // legacy items wouldn't go through the same machinery).
    const onEdit =
      ownedForEdit && item.type === 'text'
        ? () =>
            setView({
              kind: 'editing-post',
              item,
              channelID: channel.channelID,
              returnTo: readingView,
            })
        : undefined
    const readerProps = {
      item,
      channelName: channel.name,
      onBack,
      backLabel,
      sidebar,
      rightSidebar,
      pinInput: {
        item,
        channel: {
          authorHandle: channel.authorHandle,
          channelID: channel.channelID,
          name: channel.name,
        },
        target: postTarget(channel.channelID, item.publishedAt),
      },
      onEdit,
      // So the page's gestures match the row's — a post that can be circulated from the
      // feed can be circulated from its own page.
      entry: { ...view.entry, item },
      // Every reader shows the post's conversation, and a comment is written by a PERSON
      // rather than a channel — so every reader needs somewhere to send you when you tap
      // whoever wrote one. It was on the text reader alone while only its body carried
      // mentions.
      onHandleClick: (handle: string) =>
        setView({ kind: 'handle-directory', handle, returnTo: readingView }),
      // Opening a comment from the post's own thread. Same page a circulated one opens.
      onOpenComment: (comment: ThreadEntry) =>
        setView({
          kind: 'reading-comment',
          comment,
          post: { channelID: channel.channelID, publishedAt: item.publishedAt },
          on: { channelID: channel.channelID, publishedAt: item.publishedAt },
          channel,
          returnTo: readingView,
        }),
    }
    if (item.type === 'image') return <ReadImage {...readerProps} />
    if (item.type === 'audio') return <ReadAudio {...readerProps} />
    if (item.type === 'video') return <ReadVideo {...readerProps} />
    if (item.type === 'file') return <ReadFile {...readerProps} />
    if (item.type === 'app') return <ReadApp {...readerProps} />
    return <ReadText {...readerProps} />
  }

  const composerSlot = (() => {
    if (myChannels.length === 0) {
      return (
        <button
          type="button"
          onClick={gotoCreating}
          className="w-full text-left px-4 py-3 border border-neutral-200 rounded-lg bg-white text-sm text-neutral-500 hover:text-neutral-900 hover:bg-neutral-50 transition-colors cursor-pointer"
        >
          Create a channel to start publishing →
        </button>
      )
    }
    return <Compose channels={myChannels} />
  })()

  if (docRestore === 'outdated') return <OutdatedAccount />

  if (
    !settingsLoaded &&
    subscriptions.length === 0 &&
    myChannels.length === 0
  ) {
    return (
      <div className="flex-1 flex items-center justify-center p-6">
        <div className="max-w-md w-full text-center space-y-3">
          <div className="inline-flex items-center gap-2 text-neutral-500 text-sm">
            <span className="size-2 rounded-full bg-green-500 animate-pulse" />
            Restoring your channels from Sia…
          </div>
          <p className="text-neutral-400 text-xs">
            Pulling your settings from Sia. Should only take a moment.
          </p>
        </div>
      </div>
    )
  }

  if (reading.length === 0) {
    return (
      <FormCard
        sidebar={renderSidebar(undefined, true)}
        rightSidebar={renderPinSidebar()}
      >
        <div className="text-center space-y-6">
          <div className="space-y-2">
            <h1 className="text-2xl font-semibold text-neutral-900">
              Your feed is empty
            </h1>
            <p className="text-neutral-600 text-sm">
              Subscribe to a channel, or create one of your own.
            </p>
          </div>
          <div className="flex flex-col sm:flex-row gap-2 sm:justify-center">
            <button
              type="button"
              onClick={() => setView({ kind: 'subscribing' })}
              className="px-4 py-2.5 bg-green-600 hover:bg-green-700 text-white text-sm font-medium rounded-lg transition-colors"
            >
              Subscribe to a channel
            </button>
            <button
              type="button"
              onClick={gotoCreating}
              className="px-4 py-2.5 bg-neutral-100 hover:bg-neutral-200 text-neutral-900 text-sm font-medium rounded-lg transition-colors"
            >
              Create a channel
            </button>
          </div>
          {myChannels.length > 0 && (
            <div>
              <button
                type="button"
                onClick={() => setView({ kind: 'channels' })}
                className="text-xs text-neutral-500 hover:text-neutral-900 transition-colors underline underline-offset-2"
              >
                Your channels ({myChannels.length})
              </button>
            </div>
          )}
        </div>
      </FormCard>
    )
  }

  const idleView = view as Extract<View, { kind: 'idle' }>

  return (
    <div className="flex-1 p-6 lg:min-h-0">
      <div className="flex flex-col gap-6 lg:h-full lg:min-h-0 lg:flex-row lg:items-start">
        {renderSidebar(undefined, true)}
        <div className="flex-1 space-y-6 min-w-0 lg:max-h-full lg:overflow-y-auto">
          {composerSlot}
          <HomeFeed
            onItemClick={(entry) => setView(opened(entry, idleView))}
            onEditPost={(entry) => editPost(entry, idleView)}
            onChannelClick={(authorHandle, channelID) =>
              setView({
                kind: 'viewing-channel',
                authorHandle,
                channelID,
              })
            }
            onHandleClick={(handle) =>
              setView({
                kind: 'handle-directory',
                handle,
                returnTo: idleView,
              })
            }
            onErrorClick={() => setView({ kind: 'channels' })}
          />
        </div>
        <PinSidebar
          onItemClick={(ref) =>
            setView({
              kind: 'reading',
              entry: { item: ref.item, channel: ref.channel },
              returnTo: idleView,
            })
          }
          onStorageClick={() =>
            setView({ kind: 'storage', returnTo: idleView })
          }
        />
      </div>
    </div>
  )
}
