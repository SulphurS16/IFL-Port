/* The port's own door to FFmpeg's H.264 decoder: five functions, so that nothing of FFmpeg's own structures is needed outside. */
#include <libavcodec/avcodec.h>
#include <libavutil/mem.h>
#include <string.h>

#ifdef _WIN32
#define DOOR __declspec(dllexport)
#else
#define DOOR __attribute__((visibility("default")))
#endif

typedef struct {
    AVCodecContext *c;
    AVPacket *p;
    AVFrame *f;
} Video;

/* A picture: brightness in full size, colour in half of it, both planes of the decoder's, valid until the next call. */
typedef struct {
    const uint8_t *plane[3];
    int32_t row[3];
    int32_t width, height;
    int64_t time;
    int32_t whole_range, matrix;
} Picture;

DOOR void video_close(Video *v) {
    if (!v) return;
    avcodec_free_context(&v->c);
    av_packet_free(&v->p);
    av_frame_free(&v->f);
    av_free(v);
}
/* `threads`: how many pictures are worked on at once. */
DOOR Video *video_open(int threads) {
    const AVCodec *codec = avcodec_find_decoder(AV_CODEC_ID_H264);
    Video *v = av_mallocz(sizeof *v);
    if (!codec || !v) return NULL;
    v->c = avcodec_alloc_context3(codec);
    v->p = av_packet_alloc();
    v->f = av_frame_alloc();
    if (v->c) {
        v->c->thread_count = threads;
        v->c->thread_type = FF_THREAD_FRAME | FF_THREAD_SLICE;
    }
    if (!v->c || !v->p || !v->f || avcodec_open2(v->c, codec, NULL) < 0) {
        video_close(v);
        return NULL;
    }
    return v;
}
/* One access unit (copied); NULL: there are no more. 0: taken, 1: pictures have to be fetched first, below 0: it can't be read. */
DOOR int video_send(Video *v, const uint8_t *data, int size, int64_t time) {
    int r;
    if (!data) {
        r = avcodec_send_packet(v->c, NULL);
    } else {
        if ((r = av_new_packet(v->p, size)) < 0) return r;
        memcpy(v->p->data, data, size);
        v->p->pts = time;
        r = avcodec_send_packet(v->c, v->p);
        av_packet_unref(v->p);
    }
    return r == AVERROR(EAGAIN) ? 1 : r == AVERROR_EOF ? 0 : r;
}
/* The next picture in the order they are shown. 1: here it is, 0: not yet, 2: that was the last one, below 0: an error. */
DOOR int video_receive(Video *v, Picture *p) {
    int r = avcodec_receive_frame(v->c, v->f);
    if (r == AVERROR(EAGAIN)) return 0;
    if (r == AVERROR_EOF) return 2;
    if (r < 0) return r;
    if (v->f->format != AV_PIX_FMT_YUV420P && v->f->format != AV_PIX_FMT_YUVJ420P) return -1;
    for (int i = 0; i < 3; i++) {
        p->plane[i] = v->f->data[i];
        p->row[i] = v->f->linesize[i];
    }
    p->width = v->f->width;
    p->height = v->f->height;
    p->time = v->f->pts;
    p->whole_range = v->f->color_range == AVCOL_RANGE_JPEG;
    p->matrix = v->f->colorspace;
    return 1;
}
/* From the beginning again. */
DOOR void video_reset(Video *v) {
    avcodec_flush_buffers(v->c);
}
