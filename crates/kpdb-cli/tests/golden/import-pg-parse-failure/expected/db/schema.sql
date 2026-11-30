CREATE TABLE public.good (
    id integer PRIMARY KEY
);

CREATE TABLE public.broken (
    id integer,
    name varchar(20 NOT NULL
);

CREATE TABLE public.also_good (
    id integer PRIMARY KEY,
    good_id integer REFERENCES public.good (id)
);

CREATE TABLE public.broken_again ( ;
