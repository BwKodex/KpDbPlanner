-- A small PostgreSQL schema, in the style of pg_dump --schema-only.
SET statement_timeout = 0;
SET client_encoding = 'UTF8';

CREATE TYPE public.order_status AS ENUM ('new', 'paid', 'shipped');

CREATE SEQUENCE public.ticket_seq START WITH 1000 INCREMENT BY 1;

CREATE TABLE public.customer (
    id integer GENERATED ALWAYS AS IDENTITY,
    email character varying(255) NOT NULL,
    name text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT customer_pkey PRIMARY KEY (id),
    CONSTRAINT customer_email_key UNIQUE (email)
);

CREATE TABLE public."Order" (
    id bigserial PRIMARY KEY,
    customer_id integer NOT NULL REFERENCES public.customer (id) ON DELETE CASCADE,
    status public.order_status DEFAULT 'new' NOT NULL,
    ticket integer DEFAULT nextval('public.ticket_seq'::regclass),
    total numeric(12,2) NOT NULL DEFAULT 0,
    meta jsonb,
    CONSTRAINT order_total_positive CHECK (total >= 0)
);

CREATE INDEX order_customer_idx ON public."Order" USING btree (customer_id);

CREATE TABLE billing.invoice (
    id integer PRIMARY KEY,
    order_id bigint NOT NULL,
    issued date NOT NULL
);

ALTER TABLE ONLY billing.invoice
    ADD CONSTRAINT invoice_order_fk FOREIGN KEY (order_id) REFERENCES public."Order" (id);

CREATE TABLE billing.customer (
    id integer PRIMARY KEY,
    vat text
);

CREATE VIEW public.open_orders AS
    SELECT o.id, c.email FROM public."Order" o JOIN public.customer c ON c.id = o.customer_id WHERE o.status <> 'shipped';

COMMENT ON TABLE public.customer IS 'People who buy things.';
COMMENT ON COLUMN public.customer.email IS 'Login and contact address.';

CREATE EXTENSION IF NOT EXISTS pgcrypto;
