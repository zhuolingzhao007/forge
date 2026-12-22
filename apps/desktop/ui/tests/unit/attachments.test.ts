import { describe, expect, test } from "nsh/test";
import { attachmentMetaOf, attachmentPayloadOf } from "../../src/lib/attachments";
import type { ChatAttachment } from "../../src/types";

const att: ChatAttachment = {
  id: "a1",
  name: "shot.png",
  kind: "image",
  mimeType: "image/png",
  size: 1234,
  dataBase64: "QUJD",
} as ChatAttachment;

describe("attachments", () => {
  test("attachmentMetaOf keeps metadata only", () => {
    expect(attachmentMetaOf(att)).toEqual({
      name: "shot.png",
      kind: "image",
      mimeType: "image/png",
      size: 1234,
    });
    expect(Object.keys(attachmentMetaOf(att)).sort()).toEqual(["kind", "mimeType", "name", "size"]);
  });

  test("attachmentPayloadOf adds base64 data to the metadata", () => {
    const payload = attachmentPayloadOf(att);
    expect(payload).toEqual({
      name: "shot.png",
      kind: "image",
      mimeType: "image/png",
      size: 1234,
      dataBase64: "QUJD",
    });
    expect(payload).not.toBe(attachmentMetaOf(att));
  });
});
