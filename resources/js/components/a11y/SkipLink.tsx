import { Link, usePage } from '@inertiajs/react';
import type { ReactNode } from 'react';
import { useI18n } from '@/lib/i18n/provider';

/** SkipLink: skip to #main-content, visually-hidden until focused. */
export function SkipLink({ className }: { className?: string } = {}) {
    const { t } = useI18n();
    const { url } = usePage<{ csrfToken?: string }>();

    return (
        <Link
            href="#main-content"
            className={`skip-link ${className ?? ''}`}
            tabIndex={-1}
        >
            {t('common.skipToContent')}
        </Link>
    );
}