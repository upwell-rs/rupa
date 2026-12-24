-- What the migrations of common tools look like.
CREATE TABLE "User" (
    "id" INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    "email" TEXT NOT NULL,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "score" DECIMAL NOT NULL DEFAULT 0.0
);
-- CreateIndex
CREATE UNIQUE INDEX "User_email_key" ON "User"("email");
CREATE TABLE "Post" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "authorId" INTEGER NOT NULL,
    CONSTRAINT "Post_authorId_fkey" FOREIGN KEY ("authorId") REFERENCES "User" ("id") ON DELETE RESTRICT ON UPDATE CASCADE
);

CREATE TABLE IF NOT EXISTS "app_question" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "question_text" varchar(200) NOT NULL, "pub_date" datetime NOT NULL);
CREATE TABLE "app_choice" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "votes" integer unsigned NOT NULL CHECK ("votes" >= 0), "question_id" bigint NOT NULL REFERENCES "app_question" ("id") DEFERRABLE INITIALLY DEFERRED);
CREATE INDEX "app_choice_question_id_c5b4b260" ON "app_choice" ("question_id");

create table "password_resets" ("email" varchar not null, "token" varchar not null, "created_at" datetime);
create index "password_resets_email_index" on "password_resets" ("email");
CREATE TABLE IF NOT EXISTS "articles" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "title" varchar DEFAULT 'none' NOT NULL, "created_at" datetime(6) NOT NULL);

CREATE TABLE `users` (
	`id` integer PRIMARY KEY NOT NULL,
	`email` text NOT NULL,
	`role` text DEFAULT 'user' NOT NULL,
	`at` integer DEFAULT (unixepoch()) NOT NULL
);
CREATE UNIQUE INDEX `users_email_unique` ON `users` (`email`);

-- next
CREATE TABLE "new_Post" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "authorId" INTEGER,
    "title" TEXT NOT NULL DEFAULT 'untitled',
    CONSTRAINT "Post_authorId_fkey" FOREIGN KEY ("authorId") REFERENCES "User" ("id") ON DELETE SET NULL ON UPDATE CASCADE
);
INSERT INTO "new_Post" ("authorId", "id") SELECT "authorId", "id" FROM "Post";
DROP TABLE "Post";
ALTER TABLE "new_Post" RENAME TO "Post";

CREATE TABLE "new__app_choice" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "label" varchar(200) NOT NULL, "votes" integer unsigned NOT NULL CHECK ("votes" >= 0), "question_id" bigint NOT NULL REFERENCES "app_question" ("id") DEFERRABLE INITIALLY DEFERRED);
INSERT INTO "new__app_choice" ("id", "votes", "question_id", "label") SELECT "id", "votes", "question_id", 'it''s' FROM "app_choice";
DROP TABLE "app_choice";
ALTER TABLE "new__app_choice" RENAME TO "app_choice";
CREATE INDEX "app_choice_question_id_c5b4b260" ON "app_choice" ("question_id");

ALTER TABLE `users` ADD `name` text;
ALTER TABLE "articles" ADD COLUMN "body" text;
alter table "password_resets" rename column "token" to "secret";
drop index "password_resets_email_index";
