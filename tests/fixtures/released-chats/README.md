# Chats and a space as release 0.6.87 saved them

A learner's data folder from before every chat had a space: the space Linear Algebra, the chat Eigenvalues in it, and two chats in no space (Logarithms, a study chat, and A question about limits, a plain chat). Each chat holds the learner's first message.

The 0.6.87 release's own store wrote these files, and they are copied in as it wrote them. Never edit them by hand. To make them again:

1. Make a throwaway worktree of the tag: `git worktree add --detach <folder> v0.6.87`.
2. In it, add a test to `crates/store/tests/` that builds `Stores::new` on a temporary data folder, then calls `spaces.create_space`, `chats.create_chat` three times and `chats.save_messages` with `new_user_message` for each chat.
3. Run that test, copy the data folder's `chats/` and `spaces/` here, and remove the worktree.

`crates/app/src/layout_check/screens_unsorted.rs` opens the window on them and checks that no file changes.
