CREATE TABLE users (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  username TEXT NOT NULL UNIQUE,
  password_hash TEXT NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE genres (id BIGINT PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE movies (
  id BIGINT PRIMARY KEY,
  title_ko TEXT NOT NULL,
  title_en TEXT NOT NULL DEFAULT '',
  overview TEXT NOT NULL DEFAULT '',
  score DOUBLE PRECISION NOT NULL CHECK (score BETWEEN 0 AND 10),
  poster_url TEXT NOT NULL,
  poster_thumb_url TEXT NOT NULL,
  release_date DATE,
  certification TEXT NOT NULL DEFAULT '',
  genre_id BIGINT NOT NULL REFERENCES genres(id)
);
CREATE TABLE people (id BIGINT PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE movie_credits (
  movie_id BIGINT NOT NULL REFERENCES movies(id) ON DELETE CASCADE,
  person_id BIGINT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK (role IN ('director', 'cast')),
  PRIMARY KEY (movie_id, person_id, role)
);
CREATE TABLE posts (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  movie_id BIGINT NOT NULL REFERENCES movies(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  content TEXT NOT NULL,
  score SMALLINT NOT NULL CHECK (score BETWEEN 1 AND 10),
  published BOOLEAN NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX posts_movie_id_idx ON posts (movie_id);
CREATE INDEX posts_user_id_idx ON posts (user_id);
CREATE TABLE hashtags (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  tag TEXT NOT NULL UNIQUE
);
CREATE TABLE post_hashtags (
  post_id BIGINT NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
  hashtag_id BIGINT NOT NULL REFERENCES hashtags(id) ON DELETE CASCADE,
  -- Order of first appearance in the post, so tags come back the way they were written.
  position INT NOT NULL,
  PRIMARY KEY (post_id, hashtag_id)
);
