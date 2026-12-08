# Local patch

softbuffer 0.4.8 from crates.io (MIT / Apache-2.0, see LICENSE-*), with one change:
the Wayland backend allocates `Argb8888` shm buffers instead of `Xrgb8888`, so the
compositor uses the alpha channel and Tern's background opacity works on Wayland.
Tern sets the alpha byte of every pixel (premultiplied) in `render::apply_opacity`.

Drop this copy once upstream softbuffer supports transparency.
