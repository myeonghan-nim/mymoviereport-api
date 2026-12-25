"""One-off converter: the 2019 Django fixture -> seed/movies.json.

Kept as a record of where the seed came from. Usage:

    gh api repos/MYMOVIEREPORT/mymoviereport-backend/contents/movies/fixtures/movies.json \
        -H "Accept: application/vnd.github.raw" > /tmp/fixture.json
    python3 scripts/convert_fixture.py /tmp/fixture.json > seed/movies.json
"""

import json
import sys

# The 2019 collector wrote this date when the source had no release date.
NO_RELEASE_DATE = "9999-12-31"


def clean_name(name: str) -> str:
    # The search API the collector used wrapped the matched part of a name in <b> tags.
    return name.replace("<b>", "").replace("</b>", "")


def main(path: str) -> None:
    with open(path, encoding="utf-8") as file:
        rows = json.load(file)

    by_model: dict[str, list[dict]] = {}
    for row in rows:
        by_model.setdefault(row["model"], []).append(row)

    director_names = {row["pk"]: clean_name(row["fields"]["name"]) for row in by_model["movies.director"]}
    actor_names = {row["pk"]: clean_name(row["fields"]["name"]) for row in by_model["movies.actor"]}

    # Directors and actors were separate tables; one person can be in both.
    names = sorted(set(director_names.values()) | set(actor_names.values()))
    person_id = {name: index for index, name in enumerate(names, start=1)}

    def people_ids(pks: list[int], source: dict[int, str]) -> list[int]:
        return sorted({person_id[source[pk]] for pk in pks})

    movies = []
    for row in sorted(by_model["movies.movie"], key=lambda row: row["pk"]):
        fields = row["fields"]
        release_date = fields["release_date"]
        movies.append(
            {
                "id": row["pk"],
                "title_ko": fields["title_ko"],
                "title_en": fields["title_en"],
                "overview": fields["description"],
                "score": float(fields["score"]),
                "poster_url": fields["poster_url"],
                "poster_thumb_url": fields["mini_poster_url"],
                "release_date": None if release_date == NO_RELEASE_DATE else release_date,
                "certification": fields["watch_grade"],
                "genre_id": fields["genre"],
                "directors": people_ids(fields["directors"], director_names),
                "cast": people_ids(fields["actors"], actor_names),
            }
        )

    seed = {
        "genres": [
            {"id": row["pk"], "name": row["fields"]["name"]}
            for row in sorted(by_model["movies.genre"], key=lambda row: row["pk"])
        ],
        "people": [{"id": person_id[name], "name": name} for name in names],
        "movies": movies,
    }
    json.dump(seed, sys.stdout, ensure_ascii=False, indent=1)
    sys.stdout.write("\n")
    print(
        f"genres={len(seed['genres'])} people={len(seed['people'])} movies={len(movies)}",
        file=sys.stderr,
    )


if __name__ == "__main__":
    main(sys.argv[1])
