//! What Beeline says to Spotify's Web API and how it reads the answers: addresses, bodies,
//! the sign-in without a secret (PKCE) and the errors. No I/O: the requests are sent by the app.

mod answers;
mod calls;
mod sign_in;

pub use answers::{
    Found, Picture, Playlist, Queue, Song, Trouble, choose_device, read_context, read_found,
    read_playlists, read_queue, read_recent, read_saved, trouble,
};
pub use calls::{Call, Playable, Verb, devices, play, player, playlists, queue, recent, save, saved, search, shuffle, skip};
pub use sign_in::{
    ACCOUNTS_HOST, API_HOST, Callback, REGISTERED_REDIRECT, TOKEN_PATH, Tokens, authorize_address,
    base64url, client_id, code_form, encode, read_callback, read_tokens, redirect_address,
    refresh_form,
};
